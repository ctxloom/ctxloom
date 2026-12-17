//! The edge adapter's pure conversions and its wrappers over a real `App`.

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::Rejected;
use angzarr_embedded::{Failure, KernelError, Malformed};
use run_ports::Arrival;

use crate::{host_arrival, projector_failures, unserved};

/// The core's own Arrival converts to the host's, loopback to loopback and ip to ip.
#[test]
fn the_cores_arrival_is_the_hosts() {
    assert_eq!(
        host_arrival(Arrival::Loopback),
        angzarr_embedded_host::Arrival::Loopback
    );
    assert_eq!(
        host_arrival(Arrival::Ip),
        angzarr_embedded_host::Arrival::Ip
    );
}

/// A domain the host hides keeps its real name for the host's log, while the caller is answered
/// the kernel's unknown-domain failure.
#[test]
fn a_hidden_domain_is_hidden_and_answered_as_unknown() {
    let hidden = angzarr_embedded_host::Unserved::Hidden {
        answer: Failure::Kernel(KernelError::Malformed(Malformed::UnknownAggregate {
            aggregate: "runs".to_string(),
        })),
        hidden: angzarr_embedded_host::NotExposed {
            aggregate: "runs".to_string(),
            arrival: angzarr_embedded_host::Arrival::Ip,
            expose: angzarr_embedded_host::config::Expose::None,
        },
    };
    let converted = unserved(hidden);
    assert_eq!(
        converted,
        run_ports::Unserved::Hidden {
            domain: "runs".to_string()
        }
    );
    assert_eq!(
        converted.answer(),
        Failure::Kernel(KernelError::Malformed(Malformed::UnknownAggregate {
            aggregate: "runs".to_string()
        }))
    );
}

/// A kernel failure the host did not hide reaches the core unchanged.
#[test]
fn a_kernel_failure_is_passed_as_it_is() {
    let failure = Failure::Kernel(KernelError::Malformed(Malformed::NoCover));
    let converted = unserved(angzarr_embedded_host::Unserved::Failed(failure.clone()));
    assert_eq!(
        converted,
        run_ports::Unserved::Failed(run_ports::widen(failure))
    );
}

/// A projector's failure after its commit is named with its cause, whether a chain's projection
/// failure or a simple call's sync-projection failure; no other failure names one.
#[test]
fn a_projectors_failure_is_named_with_its_cause() {
    let cause = Report::new("held-projection-gap-unfilled").arg("projector", "board");
    let chain: Failure<Rejected> = Failure::Projection {
        committed: Vec::new(),
        failures: vec![("board".to_string(), cause.clone())],
        dead_letters: Vec::new(),
    };
    assert_eq!(
        projector_failures(&chain),
        [("board".to_string(), cause.clone())]
    );
    let simple: Failure<Rejected> = Failure::Kernel(KernelError::SyncProjectionFailed {
        stream: Box::default(),
        projector: "index".to_string(),
        cause: cause.clone(),
    });
    assert_eq!(projector_failures(&simple), [("index".to_string(), cause)]);
    let other: Failure<Rejected> = Failure::Kernel(KernelError::Malformed(Malformed::NoCover));
    assert!(projector_failures(&other).is_empty());
}

// The wrappers over a real `App`, with a tiny aggregate defined here so the
// crate stays ctxloom-free: the same path over the ctxloom domains is
// `ctxloom-wiring`'s `core_link` test. Mutation runs only this crate's own
// tests, so these kill the wrappers' mutants.
mod through_an_app {
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Arc;

    use angzarr_embedded::testing::MemoryStore;
    use angzarr_embedded::v1::{CommandBook, Cover, EventPage, Uuid};
    use angzarr_embedded::{pack, CommandBookExt, Registry, Sampled, Timestamp};
    use angzarr_embedded_host::config::Expose;
    use angzarr_embedded_host::App;
    use run_ports::{Arrival, Edge, Unserved};

    use crate::lamp::wire::{SwitchOff, SwitchOn};
    use crate::lamp_fixture::{register_lamp, LampAggregate};
    use crate::EmbeddedEdge;

    const DOMAIN: &str = "lamp";

    /// The events and delivery of an accepted answer.
    fn accepted(
        answered: angzarr_embedded::Answered,
    ) -> (
        Option<angzarr_embedded::v1::EventBook>,
        angzarr_embedded::v1::DeliveryOutcome,
    ) {
        match answered {
            angzarr_embedded::Answered::Accepted { events, delivery } => (events, delivery),
            refused @ angzarr_embedded::Answered::Refused(_) => panic!("refused: {refused:?}"),
        }
    }

    fn cover() -> Cover {
        Cover {
            aggregate: DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([9; 16])),
            edition: None,
        }
    }

    fn book(command: &impl prost::Name) -> CommandBook {
        CommandBook::command(cover(), pack(command))
    }

    fn on() -> CommandBook {
        book(&SwitchOn {})
    }

    fn off() -> CommandBook {
        book(&SwitchOff {})
    }

    /// An edge over an application with the lamp exposed to loopback only.
    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    async fn edge() -> EmbeddedEdge<Arc<MemoryStore>> {
        let mut registry = Registry::new();
        register_lamp(&mut registry, LampAggregate::default).unwrap();
        // A reaction's failure is no caller's: the application tells its host's report callback.
        let said: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let reported = Arc::clone(&said);
        let app = App::builder(Arc::new(MemoryStore::default()), registry)
            .exposed([(DOMAIN.to_string(), Expose::Loopback)].into())
            .on_serve_report(move |report| {
                if let angzarr_embedded_host::bus::Report::Served(
                    angzarr_embedded::angzarr_bus::Report::Failed(failed),
                ) = report
                {
                    reported.lock().unwrap().push(failed.subscription.clone());
                }
            })
            .spawn_on(Arc::new(angzarr_embedded_host::TokioSpawn::current()))
            .start()
            .await
            .unwrap();
        let n = AtomicU8::new(0);
        EmbeddedEdge::new(Arc::new(app), move || {
            let n = n.fetch_add(1, Ordering::SeqCst) + 1;
            Sampled {
                now: Timestamp {
                    seconds: i64::from(n),
                    nanos: 0,
                },
                command_id: Uuid::from_bytes([0x70 | n; 16]),
            }
        })
    }

    /// handle answers the addressed stream's cover, the events it recorded, and the applied
    /// outcome.
    #[tokio::test]
    async fn handle_answers_the_addressed_streams_events() {
        let edge = edge().await;
        let (events, delivery) = accepted(edge.handle(on()).await.unwrap());
        let book = events.expect("events");
        assert_eq!(book.cover, Some(cover()));
        assert_eq!(book.pages.len(), 1);
        assert_eq!(delivery, angzarr_embedded::v1::DeliveryOutcome::Applied);
    }

    /// A command that records nothing is still answered for the stream it addressed, with no
    /// events.
    #[tokio::test]
    async fn a_command_that_records_nothing_is_answered_with_its_stream_and_no_events() {
        let edge = edge().await;
        edge.handle(on()).await.unwrap();
        let (events, _) = accepted(edge.handle(on()).await.unwrap());
        let book = events.expect("events");
        assert_eq!(book.cover, Some(cover()));
        assert!(book.pages.is_empty());
    }

    /// serve is the exposure seam: an arrival the domain is exposed to is served as handle
    /// serves it, another is hidden and records nothing.
    #[tokio::test]
    async fn serve_admits_by_arrival() {
        let edge = edge().await;
        let hidden = edge.serve(on(), Arrival::Ip).await.unwrap_err();
        assert_eq!(
            hidden,
            Unserved::Hidden {
                domain: DOMAIN.to_string()
            }
        );
        assert!(edge.events(&cover(), 0).await.unwrap().is_empty());
        let (events, _) = accepted(edge.serve(on(), Arrival::Loopback).await.unwrap());
        assert_eq!(events.expect("events").pages.len(), 1);
        assert_eq!(edge.events(&cover(), 0).await.unwrap().len(), 1);
    }

    /// The rule every upcasting test lifts the frozen `SwitchedOn` by (decision 14.155: a rule
    /// takes a type that is no longer current, and its chain ends in one that is).
    const V0_TO_V1: (&str, &[&str]) = ("toy.lamp.v0.SwitchedOn", &["toy.lamp.v1.SwitchedOn"]);

    /// An edge over `store`, a lamp whose switched-on events were recorded as another type, its
    /// upcaster's rule lifting the type `(source, answers)` names.
    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    async fn upcasting_edge_over(
        store: MemoryStore,
        (source, answers): (&str, &[&str]),
        rule: fn(
            &angzarr_embedded::Any,
        ) -> Result<angzarr_embedded::Any, angzarr_embedded::UpcastError>,
    ) -> EmbeddedEdge<Arc<MemoryStore>> {
        let mut registry = Registry::new();
        register_lamp(&mut registry, LampAggregate::default).unwrap();
        registry
            .upcast_with(
                DOMAIN,
                angzarr_embedded::Upcaster::new("lamp-upcaster", DOMAIN)
                    .on_event(source, answers, rule),
            )
            .unwrap();
        let app = App::builder(Arc::new(store), registry)
            .exposed([(DOMAIN.to_string(), Expose::Loopback)].into())
            .spawn_on(Arc::new(angzarr_embedded_host::TokioSpawn::current()))
            .start()
            .await
            .unwrap();
        let n = AtomicU8::new(0);
        EmbeddedEdge::new(Arc::new(app), move || {
            let n = n.fetch_add(1, Ordering::SeqCst) + 1;
            Sampled {
                now: Timestamp {
                    seconds: i64::from(n),
                    nanos: 0,
                },
                command_id: Uuid::from_bytes([0x70 | n; 16]),
            }
        })
    }

    /// events reads a stream through its domain's upcaster, as every other kernel reader does,
    /// because the store holds the shape it was recorded in.
    #[tokio::test]
    async fn events_are_read_through_the_domains_upcaster() {
        let store = MemoryStore::default();
        let edge = upcasting_edge_over(store.clone(), V0_TO_V1, |old| {
            Ok(angzarr_embedded::Any {
                type_url: "type.googleapis.com/toy.lamp.v1.SwitchedOn".to_string(),
                value: old.value.clone(),
            })
        })
        .await;
        record_earlier_shape(&store).await;
        let read = edge.events(&cover(), 0).await.unwrap();
        let types: Vec<_> = read
            .iter()
            .filter_map(|page| angzarr_embedded::angzarr_router::page_event(page))
            .map(|event| event.type_url.as_str())
            .collect();
        assert_eq!(types, ["type.googleapis.com/toy.lamp.v1.SwitchedOn"]);
    }

    /// A stream whose upcast rule fails is unreadable, never handed over as stored.
    #[tokio::test]
    async fn a_stream_whose_rule_fails_is_unreadable() {
        let store = MemoryStore::default();
        let edge = upcasting_edge_over(store.clone(), V0_TO_V1, |_| {
            Err(angzarr_embedded::UpcastError::AnswerKeys)
        })
        .await;
        record_earlier_shape(&store).await;
        assert!(matches!(
            edge.events(&cover(), 0).await,
            Err(angzarr_embedded::StoreError::Unreadable { .. })
        ));
    }

    /// events reads a stream from a sequence, oldest first, and returns none for an absent
    /// stream or a start past the head.
    #[tokio::test]
    async fn events_reads_from_a_sequence() {
        let edge = edge().await;
        assert!(edge.events(&cover(), 0).await.unwrap().is_empty());
        edge.handle(on()).await.unwrap();
        edge.handle(off()).await.unwrap();
        let sequences = |pages: Vec<EventPage>| {
            pages
                .into_iter()
                .map(|p| p.sequence.map_or(0, |at| at.sequence))
                .collect::<Vec<_>>()
        };
        assert_eq!(sequences(edge.events(&cover(), 0).await.unwrap()), [0, 1]);
        assert_eq!(sequences(edge.events(&cover(), 1).await.unwrap()), [1]);
        assert!(edge.events(&cover(), 2).await.unwrap().is_empty());
    }

    /// head is the sequence the stream's next event takes, 0 for an absent stream, asked
    /// without reading a page.
    #[tokio::test]
    async fn head_is_the_next_sequence_of_the_stream() {
        let edge = edge().await;
        assert_eq!(edge.head(&cover()).await.unwrap(), 0);
        edge.handle(on()).await.unwrap();
        assert_eq!(edge.head(&cover()).await.unwrap(), 1);
        edge.handle(off()).await.unwrap();
        assert_eq!(edge.head(&cover()).await.unwrap(), 2);
    }

    /// A read from a sequence upcasts only the pages it reads; pages before the start never
    /// reach the upcaster. The stream was recorded in the lamp's frozen earlier shape, which the
    /// rule lifts to the current one.
    #[tokio::test]
    async fn events_from_a_sequence_upcast_only_the_pages_read() {
        static UPCAST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let store = MemoryStore::default();
        let edge = upcasting_edge_over(store.clone(), V0_TO_V1, |old| {
            UPCAST.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(angzarr_embedded::Any {
                type_url: "type.googleapis.com/toy.lamp.v1.SwitchedOn".to_string(),
                value: old.value.clone(),
            })
        })
        .await;
        record_earlier_shape(&store).await;
        edge.handle(off()).await.unwrap();
        // Deciding `off` replayed the stream through the rule already.
        UPCAST.store(0, std::sync::atomic::Ordering::SeqCst);
        let tail = edge.events(&cover(), 1).await.unwrap();
        assert_eq!(
            tail.iter()
                .map(|p| p.sequence.map_or(0, |at| at.sequence))
                .collect::<Vec<_>>(),
            [1]
        );
        assert_eq!(UPCAST.load(std::sync::atomic::Ordering::SeqCst), 0);
        edge.events(&cover(), 0).await.unwrap();
        assert_eq!(UPCAST.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// The lamp's first event, recorded as an earlier build recorded it: its frozen shape.
    async fn record_earlier_shape(store: &MemoryStore) {
        use angzarr_embedded::v1::{event_meta::Causation, event_page, EventMeta, Sequence};
        use angzarr_embedded::{EventStore, StreamRef, Write};
        let page = EventPage {
            sequence: Some(Sequence::at(0)),
            body: Some(event_page::Body::Event(pack(
                &crate::lamp::frozen::SwitchedOn {},
            ))),
            meta: Some(EventMeta {
                causation: Some(Causation::Fact(angzarr_embedded::v1::FactCause::default())),
                ..EventMeta::default()
            }),
        };
        let cover = cover();
        let stream = StreamRef::try_from(&cover).unwrap();
        store
            .write(Write::append(DOMAIN, stream, 0, &[page]))
            .await
            .unwrap();
    }

    /// A projector of the lamp's events that always fails, as a gap fill that
    /// cannot be had does.
    struct Broken;

    impl angzarr_embedded::ProjectorHandler for Broken {
        fn name(&self) -> &str {
            "broken"
        }

        async fn dispatch(
            &self,
            _request: &angzarr_embedded::angzarr_router::cpb::ProjectRequest,
        ) -> Result<
            angzarr_embedded::angzarr_router::cpb::ProjectResponse,
            angzarr_embedded::angzarr_router::error::CodedError,
        > {
            Err(angzarr_embedded::angzarr_router::error::CodedError::bug(
                "toy-broken",
                [],
            ))
        }
    }

    /// An edge whose application runs the `Broken` projector on the lamp, and
    /// the projectors it told as failed.
    #[allow(
        clippy::disallowed_methods,
        reason = "a test kernel or store of its own"
    )]
    async fn broken_edge() -> (
        EmbeddedEdge<Arc<MemoryStore>>,
        Arc<std::sync::Mutex<Vec<String>>>,
    ) {
        let mut registry = Registry::new();
        register_lamp(&mut registry, LampAggregate::default).unwrap();
        registry
            .described_projector(
                angzarr_embedded::GeneratedDescriptors::descriptor(
                    crate::lamp_fixture::descriptors::DESCRIPTORS,
                    "broken",
                )
                .unwrap(),
                Broken,
            )
            .unwrap();
        // A reaction's failure is no caller's: the application tells its host's report callback.
        let said: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let reported = Arc::clone(&said);
        let app = App::builder(Arc::new(MemoryStore::default()), registry)
            .exposed([(DOMAIN.to_string(), Expose::Loopback)].into())
            .on_serve_report(move |report| {
                if let angzarr_embedded_host::bus::Report::Served(
                    angzarr_embedded::angzarr_bus::Report::Failed(failed),
                ) = report
                {
                    reported.lock().unwrap().push(failed.subscription.clone());
                }
            })
            .spawn_on(Arc::new(angzarr_embedded_host::TokioSpawn::current()))
            .start()
            .await
            .unwrap();
        let n = AtomicU8::new(0);
        let edge = EmbeddedEdge::new(Arc::new(app), move || {
            let n = n.fetch_add(1, Ordering::SeqCst) + 1;
            Sampled {
                now: Timestamp {
                    seconds: i64::from(n),
                    nanos: 0,
                },
                command_id: Uuid::from_bytes([0x70 | n; 16]),
            }
        })
        .exposed([(DOMAIN.to_string(), Expose::Loopback)].into());
        let tell = Arc::clone(&said);
        assert!(edge.failing(Box::new(move |projector, _| {
            tell.lock().unwrap().push(projector.to_string());
        })));
        (edge, said)
    }

    /// A command that committed is answered its success when only a projector failed
    /// afterwards, and the failure is told to the application's report callback for the log.
    #[tokio::test]
    async fn handle_answers_success_when_only_a_projection_failed() {
        let (edge, said) = broken_edge().await;
        let (events, delivery) = accepted(edge.handle(on()).await.expect("the commit stands"));
        let book = events.expect("events");
        assert_eq!(book.cover, Some(cover()));
        assert_eq!(book.pages.len(), 1);
        assert_eq!(delivery, angzarr_embedded::v1::DeliveryOutcome::Applied);
        assert_eq!(*said.lock().unwrap(), ["broken"]);
        assert_eq!(edge.events(&cover(), 0).await.unwrap().len(), 1);
    }

    /// The exposure seam, the hook listener's path, also answers success when only a projector
    /// failed after the commit.
    #[tokio::test]
    async fn serve_answers_success_when_only_a_projection_failed() {
        let (edge, said) = broken_edge().await;
        let answered = edge
            .serve(on(), Arrival::Loopback)
            .await
            .expect("the commit stands");
        assert_eq!(accepted(answered).0.expect("events").pages.len(), 1);
        assert_eq!(*said.lock().unwrap(), ["broken"]);
    }

    /// A simple request whose named projector failed is answered its success with no
    /// projection, and the failure is told.
    #[tokio::test]
    async fn serve_sync_answers_without_the_projection_when_the_named_one_failed() {
        let (edge, said) = broken_edge().await;
        let synced = edge
            .serve_sync(on(), vec!["broken".to_string()], Arrival::Loopback)
            .await
            .expect("the commit stands");
        assert!(synced.projections.is_empty());
        let (events, delivery) = accepted(synced.answered);
        assert_eq!(delivery, angzarr_embedded::v1::DeliveryOutcome::Applied);
        assert_eq!(events.expect("events").cover, Some(cover()));
        assert_eq!(*said.lock().unwrap(), ["broken"]);
        assert_eq!(edge.events(&cover(), 0).await.unwrap().len(), 1);
    }

    /// What an edge told of the books it applied: each one's arrival.
    type Told = Arc<std::sync::Mutex<Vec<Arrival>>>;

    fn telling(edge: &EmbeddedEdge<Arc<MemoryStore>>) -> Told {
        let told: Told = Arc::default();
        let tell = Arc::clone(&told);
        assert!(
            edge.telling(Box::new(move |input: run_ports::Input<'_>, arrival| {
                assert_eq!(input.cover(), Some(&cover()));
                tell.lock().unwrap().push(arrival);
            }))
        );
        assert!(!edge.telling(Box::new(|_, _| {})), "set once");
        told
    }

    /// A book applied is told with its arrival (a handle is the core's own, loopback); one
    /// refused or hidden is not told.
    #[tokio::test]
    async fn each_book_applied_is_told_with_its_arrival_and_no_other() {
        let edge = edge()
            .await
            .exposed([(DOMAIN.to_string(), Expose::Loopback)].into());
        let told = telling(&edge);
        edge.handle(on()).await.unwrap();
        assert!(edge.serve(off(), Arrival::Ip).await.is_err(), "hidden");
        edge.serve(off(), Arrival::Loopback).await.unwrap();
        assert!(edge
            .serve_sync(on(), vec!["nobody".to_string()], Arrival::Loopback)
            .await
            .is_err());
        assert_eq!(
            *told.lock().unwrap(),
            [Arrival::Loopback, Arrival::Loopback]
        );
    }

    /// A simple request is the kernel's handle_sync behind the edge's exposure: a hidden domain
    /// is hidden, and an exposed one naming an unrun projector is refused before anything is
    /// recorded.
    #[tokio::test]
    async fn serve_sync_is_the_kernels_handle_sync_behind_the_exposure() {
        let edge = edge()
            .await
            .exposed([(DOMAIN.to_string(), Expose::Loopback)].into());
        let named = vec!["nobody".to_string()];
        let hidden = edge
            .serve_sync(on(), named.clone(), Arrival::Ip)
            .await
            .unwrap_err();
        assert_eq!(
            hidden,
            Unserved::Hidden {
                domain: DOMAIN.to_string()
            }
        );
        let refused = edge
            .serve_sync(on(), named, Arrival::Loopback)
            .await
            .unwrap_err();
        assert!(
            matches!(
                refused,
                Unserved::Failed(angzarr_embedded::Failure::Kernel(
                    angzarr_embedded::KernelError::SyncProjectorNotSubscribed { .. }
                ))
            ),
            "{refused:?}"
        );
        assert!(edge.events(&cover(), 0).await.unwrap().is_empty());
    }
}

/// A domain exposed to the network is reached from either side, one exposed to loopback from it
/// alone, and an unlisted one from neither; a coverless book is not hidden.
#[test]
fn a_simple_requests_domain_is_hidden_as_its_exposure_says() {
    use angzarr_embedded::v1::{CommandBook, Cover};
    use angzarr_embedded_host::config::Expose;
    let exposed = std::collections::BTreeMap::from([
        ("open".to_string(), Expose::Ip),
        ("near".to_string(), Expose::Loopback),
    ]);
    let book = |domain: &str| CommandBook {
        cover: Some(Cover {
            aggregate: domain.to_string(),
            root: None,
            edition: None,
        }),
        page: None,
    };
    let hidden = |domain: &str, arrival| crate::hidden(&exposed, &book(domain), arrival);
    assert_eq!(hidden("open", Arrival::Ip), None);
    assert_eq!(hidden("open", Arrival::Loopback), None);
    assert_eq!(hidden("near", Arrival::Loopback), None);
    assert_eq!(hidden("near", Arrival::Ip), Some("near".to_string()));
    assert_eq!(hidden("none", Arrival::Loopback), Some("none".to_string()));
    let coverless = CommandBook {
        cover: None,
        page: None,
    };
    assert_eq!(crate::hidden(&exposed, &coverless, Arrival::Ip), None);
}
