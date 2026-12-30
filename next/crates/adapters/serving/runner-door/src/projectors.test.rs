use std::sync::atomic::{AtomicUsize, Ordering};

use angzarr_embedded::angzarr_router::cpb::ProjectorService as _;
use angzarr_embedded::v1::{Cover, EventBook, Uuid};
use angzarr_embedded::Deadline;

use super::*;

/// What the daemon's handler is given: it counts the deliveries.
#[derive(Default)]
struct Counts(AtomicUsize);

impl angzarr_embedded::angzarr_router::cpb::ProjectorService for Counts {
    fn project<'a>(
        &'a self,
        _: &'a ProjectRequest,
        _: Deadline,
    ) -> angzarr_embedded::BoxFuture<
        'a,
        Result<ProjectResponse, angzarr_embedded::angzarr_router::error::CodedError>,
    > {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(Ok(ProjectResponse::default())))
    }
}

fn about(run: &str) -> ProjectRequest {
    ProjectRequest {
        events: Some(EventBook {
            cover: Some(Cover {
                aggregate: "run".to_owned(),
                root: Some(Uuid::from_bytes(worker_rules::run_root(run))),
                edition: None,
            }),
            ..EventBook::default()
        }),
    }
}

fn of(run: &str, counts: &Arc<Counts>) -> OfRun {
    OfRun {
        inner: Arc::clone(counts) as Arc<HandlerOf>,
        root: worker_rules::run_root(run).to_vec(),
    }
}

#[tokio::test]
async fn what_is_delivered_for_the_run_of_the_key_is_given_to_the_handler() {
    let counts = Arc::new(Counts::default());
    let taken = of("call-1.1", &counts)
        .project(
            &about("call-1.1"),
            Deadline::within(std::time::Duration::from_secs(5)),
        )
        .await;
    assert!(taken.is_ok());
    assert_eq!(counts.0.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn what_is_delivered_for_another_run_is_refused_and_the_handler_is_never_given_it() {
    let counts = Arc::new(Counts::default());
    let refused = of("call-1.1", &counts)
        .project(
            &about("call-2.1"),
            Deadline::within(std::time::Duration::from_secs(5)),
        )
        .await
        .expect_err("refused");
    assert_eq!(refused.key, "runner-door-not-your-run");
    // And what names no stream at all.
    let nothing = of("call-1.1", &counts)
        .project(
            &ProjectRequest::default(),
            Deadline::within(std::time::Duration::from_secs(5)),
        )
        .await;
    assert!(nothing.is_err());
    assert_eq!(counts.0.load(Ordering::SeqCst), 0);
}
