//! The daemon listener's admission at its transport: the user's bearer, a
//! runner's attach key, and a runner's bootstrap token until it is spent.

use std::sync::Arc;

use bearer_token::Token;
use local_serve::{BearerVerifier, Verdict};
use run_ports::{Bearer, TokenSource};
use runs_application::{
    ChildEvidence, ChildPlans, Identity, MemoryRunRecords, RunFacts, RunGate, RunRecord, RunRecords,
};

use super::DaemonBearers;

const RUN: &str = "5f0c7a52-1111-5111-8111-000000000001";

fn user() -> Token {
    Token::from_bytes([76; 32])
}

fn attach() -> Token {
    Token::from_bytes([11; 32])
}

fn bootstrap() -> Token {
    Token::from_bytes([1; 32])
}

struct NoPlans;

impl ChildPlans for NoPlans {
    fn plan(&self, _: &RunFacts, _: &sessions::LaunchChild) -> Option<ChildEvidence> {
        None
    }
}

struct Mints;

impl TokenSource for Mints {
    fn mint(&self) -> Token {
        attach()
    }
}

/// The run `RUN`, its attach key issued when `issued`.
fn gate(issued: bool) -> Arc<RunGate> {
    let uuid = |text: &str| angzarr_embedded::v1::Uuid {
        value: uuid::Uuid::parse_str(text)
            .unwrap()
            .as_bytes()
            .to_vec()
            .into(),
    };
    let records = Arc::new(MemoryRunRecords::default());
    records.launched(
        RUN,
        RunRecord {
            facts: RunFacts {
                identity: Identity {
                    run: uuid(RUN),
                    session: uuid("5f0c7a52-2222-5222-8222-000000000002"),
                    incarnation: 1,
                    harp: "amber-swift-owl".to_string(),
                    depth: 0,
                },
                project_id: "calm-otter".to_string(),
            },
            delegation_limit: 0,
            fact_urls: Vec::new(),
            bootstrap: bootstrap().digest(),
            attach: issued.then(|| attach().digest()),
        },
    );
    Arc::new(RunGate::new(
        records as Arc<dyn RunRecords>,
        Arc::new(NoPlans),
        Arc::new(Mints),
    ))
}

async fn admits(bearers: &DaemonBearers, bearer: &str) -> bool {
    matches!(bearers.verify(bearer).await, Verdict::Admit(_))
}

fn runner(token: &Token) -> String {
    Bearer::compose(RUN, token).expose().to_string()
}

#[tokio::test]
async fn the_users_bearer_is_admitted_as_it_always_was() {
    let bearers = DaemonBearers::user(user().digest()).with_runners(gate(true));
    assert!(admits(&bearers, Bearer::user(&user()).expose()).await);
}

#[tokio::test]
async fn a_runners_attach_key_is_admitted() {
    let bearers = DaemonBearers::user(user().digest()).with_runners(gate(true));
    assert!(admits(&bearers, &runner(&attach())).await);
}

// The bootstrap token reaches the runner service's exchange, so the
// transport lets it through while it is unspent.
#[tokio::test]
async fn a_runners_unspent_bootstrap_token_is_admitted() {
    let bearers = DaemonBearers::user(user().digest()).with_runners(gate(false));
    assert!(admits(&bearers, &runner(&bootstrap())).await);
}

#[tokio::test]
async fn a_spent_bootstrap_token_is_refused() {
    let bearers = DaemonBearers::user(user().digest()).with_runners(gate(true));
    assert!(!admits(&bearers, &runner(&bootstrap())).await);
}

#[tokio::test]
async fn an_unknown_bearer_is_refused() {
    let bearers = DaemonBearers::user(user().digest()).with_runners(gate(true));
    assert!(!admits(&bearers, Bearer::user(&Token::from_bytes([9; 32])).expose()).await);
    assert!(!admits(&bearers, "not a bearer").await);
}

// A daemon that hosts no runners admits the user's bearer alone.
#[tokio::test]
async fn without_runners_a_runners_key_is_refused() {
    let bearers = DaemonBearers::user(user().digest());
    assert!(!admits(&bearers, &runner(&attach())).await);
    assert!(admits(&bearers, Bearer::user(&user()).expose()).await);
}
