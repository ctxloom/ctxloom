//! A scripted runner for the tests: the agent's service, served as the real door serves it
//! (`local-serve`, one key), answering what a test says and noting what it was asked. This crate may
//! not see `door-grpc`, so this stands where it would.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use bearer_token::Token;
use door_proto::agent::v1 as wire;
use door_proto::agent::v1::agent_door_server::{AgentDoor, AgentDoorServer};
use local_record::Record;
use local_serve::{DigestVerifier, LocalServer};
use local_tls::CertNames;
use tokio::sync::{oneshot, Notify};
use tonic::{Request, Response, Status};

use crate::Link;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    Report {
        call: String,
        event: String,
        input: Vec<u8>,
    },
    Ask {
        call: String,
        tool: String,
        input: Vec<u8>,
        options: Vec<String>,
    },
    Tool {
        call: String,
        tool: wire::tool_request::Tool,
    },
}

#[derive(Default)]
pub struct State {
    pub seen: Mutex<Vec<Seen>>,
    /// How many of the next calls are noted and then answered `Unavailable`, as a call whose answer is lost.
    pub lose: AtomicUsize,
    /// Calls that are noted and never answered.
    pub hang: AtomicBool,
    pub report_output: Mutex<Vec<u8>>,
    pub tool_answer: Mutex<Option<wire::tool_answer::Answer>>,
    pub ask_answer: Mutex<Option<wire::ask_answer::Answer>>,
    /// Told when a hanging ask begins.
    pub started: Notify,
    /// Told when the future of a hanging ask is dropped.
    pub dropped: Mutex<Option<oneshot::Sender<()>>>,
}

impl State {
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    fn note(&self, seen: Seen) -> Result<(), Status> {
        self.seen.lock().unwrap().push(seen);
        let lost = self
            .lose
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok();
        if lost {
            return Err(Status::unavailable("the answer was lost"));
        }
        Ok(())
    }

    async fn maybe_hang(&self) {
        if self.hang.load(Ordering::SeqCst) {
            struct Guard(Option<oneshot::Sender<()>>);
            impl Drop for Guard {
                fn drop(&mut self) {
                    if let Some(tx) = self.0.take() {
                        let _ = tx.send(());
                    }
                }
            }
            let _guard = Guard(self.dropped.lock().unwrap().take());
            self.started.notify_one();
            std::future::pending::<()>().await;
        }
    }
}

struct Door(Arc<State>);

#[tonic::async_trait]
impl AgentDoor for Door {
    async fn report(
        &self,
        r: Request<wire::ReportRequest>,
    ) -> Result<Response<wire::ReportAnswer>, Status> {
        let r = r.into_inner();
        self.0.note(Seen::Report {
            call: r.call_id,
            event: r.event,
            input: r.input,
        })?;
        self.0.maybe_hang().await;
        Ok(Response::new(wire::ReportAnswer {
            output: self.0.report_output.lock().unwrap().clone(),
        }))
    }

    async fn ask_permission(
        &self,
        r: Request<wire::AskRequest>,
    ) -> Result<Response<wire::AskAnswer>, Status> {
        let r = r.into_inner();
        self.0.note(Seen::Ask {
            call: r.call_id,
            tool: r.tool,
            input: r.input,
            options: r.options,
        })?;
        self.0.maybe_hang().await;
        let answer = self.0.ask_answer.lock().unwrap().clone();
        Ok(Response::new(wire::AskAnswer { answer }))
    }

    async fn use_tool(
        &self,
        r: Request<wire::ToolRequest>,
    ) -> Result<Response<wire::ToolAnswer>, Status> {
        let r = r.into_inner();
        let tool = r.tool.expect("a test sends a tool");
        self.0.note(Seen::Tool {
            call: r.call_id,
            tool,
        })?;
        self.0.maybe_hang().await;
        let answer = self.0.tool_answer.lock().unwrap().clone();
        Ok(Response::new(wire::ToolAnswer { answer }))
    }
}

pub struct Fake {
    pub state: Arc<State>,
    pub server: Option<LocalServer>,
    pub record: Vec<u8>,
    pub key: String,
}

impl Fake {
    pub async fn start(byte: u8) -> Fake {
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let identity = local_tls::mint(
            &CertNames::dialing(loopback),
            SystemTime::now(),
            Duration::from_secs(3600),
        )
        .unwrap();
        let cert = identity.public().clone();
        let token = Token::from_bytes([byte; 32]);
        let state = Arc::new(State::default());
        let server = LocalServer::builder(
            SocketAddr::new(loopback, 0),
            identity,
            DigestVerifier::new(token.digest()),
        )
        .add_service(AgentDoorServer::new(Door(Arc::clone(&state))))
        .serve()
        .await
        .unwrap();
        let endpoint =
            local_record::parse_endpoint(&format!("https://{}", server.local_addr())).unwrap();
        let record = Record {
            pid: 1,
            endpoint,
            cert,
            bearer: token.clone(),
            extra: (),
        }
        .encode();
        Fake {
            state,
            server: Some(server),
            record,
            key: token.to_text().to_string(),
        }
    }

    pub fn link(&self) -> Link {
        Link::from_bytes(&self.record, "test").unwrap()
    }

    /// The runner is gone: nothing listens at its address any more.
    pub async fn stop(&mut self) {
        if let Some(server) = self.server.take() {
            server
                .stop_within(Duration::from_millis(200))
                .await
                .unwrap();
        }
    }
}
