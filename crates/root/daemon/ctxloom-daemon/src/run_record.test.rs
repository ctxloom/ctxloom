//! The stream a run's record is addressed to.

use super::cover;

/// A run's stream is the one its id names: an id that is no UUID (or the nil UUID) is refused
/// rather than addressed as the nil stream, where every such run's notices and stop would meet.
#[test]
fn a_run_id_that_is_no_uuid_has_no_cover() {
    for run in ["not a uuid", "", "00000000-0000-0000-0000-000000000000"] {
        assert!(cover(run).is_err(), "{run:?}");
    }
    let run = "0195f0a4-7b1e-7000-8000-000000000001";
    let cover = cover(run).unwrap();
    assert_eq!(cover.aggregate, runs::RUN_DOMAIN);
    assert_eq!(
        cover.root.unwrap().value,
        uuid::Uuid::parse_str(run).unwrap().as_bytes().to_vec()
    );
}

/// The terminal run's bootstrap mint records its digest on the run's stream through the edge before it hands the token out: one more page on the run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_terminal_runs_bootstrap_token_is_recorded_on_its_run() {
    use daemon_application::RunCredentials as _;
    use run_launcher::fakes::{enqueued, run_pages, TestEdge, HARP, SESSION};
    use std::sync::Arc;

    struct Fixed;
    impl run_ports::TokenSource for Fixed {
        fn mint(&self) -> run_ports::Token {
            run_ports::Token::from_bytes([3; 32])
        }
    }
    let edge = Arc::new(TestEdge::new());
    enqueued(&edge, SESSION, HARP).await;
    let before = run_pages(&edge, SESSION).await.len();
    let credentials = super::EdgeCredentials {
        edge: Arc::clone(&edge),
        tokens: Arc::new(Fixed),
        runtime: tokio::runtime::Handle::current(),
    };
    let run = uuid::Uuid::from_slice(&runs::run_root(SESSION, 1).value)
        .unwrap()
        .to_string();
    let token = tokio::task::spawn_blocking(move || credentials.bootstrap(&run))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(token, run_ports::Token::from_bytes([3; 32]));
    assert_eq!(run_pages(&edge, SESSION).await.len(), before + 1);
}
