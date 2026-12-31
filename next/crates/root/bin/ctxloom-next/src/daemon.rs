//! The daemon: it serves the person's door at once, connects to the bus, says "serving, protocol 1" there and at a health check,
//! and, when the bus answers, starts the daemon on angzarr (`daemon-node`: its store, its workers, its policies and reactors, the
//! answers to the runners) and puts it behind the person's door in place of the interim answers. It goes on serving when it has
//! nothing to do, and ends cleanly when it is told to.
//!
//! - On the bus it answers a request on [`HELLO`] with [`serving_text`]. [inferred] The subject is this crate's choice.
//! - It is a local TLS server (`local-serve`): a loopback port of the system's choosing, a certificate of its own, a key
//!   of its own. Where it is, the certificate and the key are in its record (`Places::daemon_record`), written for its
//!   owner alone once it serves. The standard `grpc.health.v1` service is beside whatever else it serves, open to a caller
//!   with no key and reporting nothing but "serving".
//! - A bus that is away does not end the daemon: its client goes on trying, and the health check says serving.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bearer_token::Token;
use daemon_node::new_core::{NewCore, NewCoreSettings};
use daemon_node::tree_files::TreeFiles;
use daemon_node::{wait_for_bus, Daemon, Settings};
use file_system::Fs;
use futures::StreamExt;
use local_record::Record;
use local_serve::{DigestVerifier, LocalServer};
use local_tls::CertNames;
use process_env::EnvSnapshot;
use runner_wire::spoken;
use tokio::signal::unix::{signal, SignalKind};
use worker_bus::{client_options, endpoint_in, os_entropy, KeyFile, Keys};
use worker_host::Places;
use worker_ports::{Moment, PersonKeeper, SessionKeeper};

use crate::error::{boxed, Failure, NextError};
use crate::keeper::InterimKeeper;
use crate::real;
use crate::seams::Seams;
use crate::session_making::ConfigMaking;
use crate::switch::Switch;

/// The subject on which the daemon answers that it serves.
pub const HELLO: &str = "ctxloom.daemon.hello";

/// The moment at which the daemon is bound and has not yet said where: a scenario holds it here to keep a daemon from serving.
pub const STARTING: Moment = Moment::new("daemon-starting");

/// The moment at which the daemon has written its record: it serves.
pub const SERVING: Moment = Moment::new("daemon-serving");

/// How long a certificate of the daemon holds. [inferred] A year: the daemon makes a new one at each start.
const CERT_LIFETIME: Duration = Duration::from_secs(366 * 24 * 60 * 60);

/// How long the calls that are open are given to end when the daemon is told to end.
const GRACE: Duration = Duration::from_secs(5);

/// The keeper of the sessions of the new core, which is there when the daemon on angzarr is: until then the door says that it cannot
/// answer, and the client asks again.
#[derive(Default)]
struct SessionSwitch {
    keeper: std::sync::Mutex<Option<Arc<dyn SessionKeeper>>>,
    workers: std::sync::Mutex<Option<Arc<dyn worker_ports::WorkerKeeper>>>,
    /// The new core itself, held for its shutdown.
    core: tokio::sync::Mutex<Option<NewCore>>,
}

impl worker_ports::WorkerKeeper for SessionSwitch {
    fn call(
        &self,
        call: worker_ports::CallId,
        what: worker_ports::WorkerCall,
    ) -> futures::future::BoxFuture<'_, Result<worker_ports::WorkerDone, worker_ports::WorkerFailure>>
    {
        let keeper = self
            .workers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        Box::pin(async move {
            match keeper {
                Some(keeper) => keeper.call(call, what).await,
                None => Err(worker_ports::WorkerFailure::Unavailable {
                    why: "the daemon is starting".to_owned(),
                }),
            }
        })
    }

    fn keep_start(
        &self,
        place: worker_ports::RunPlace,
        hung_up: futures::future::BoxFuture<'static, ()>,
    ) -> futures::future::BoxFuture<'static, ()> {
        let keeper = self
            .workers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        // Asked now, not when the future is polled: the keeper counts the call as it is made.
        match keeper {
            Some(keeper) => keeper.keep_start(place, hung_up),
            None => Box::pin(async {}),
        }
    }
}

impl SessionSwitch {
    fn fill(&self, keeper: Arc<dyn SessionKeeper>) {
        *self
            .keeper
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(keeper);
    }
}

impl SessionSwitch {
    fn held(&self) -> Option<Arc<dyn SessionKeeper>> {
        self.keeper
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

impl SessionKeeper for SessionSwitch {
    fn follow(
        &self,
        session: String,
    ) -> futures::stream::BoxStream<'static, Result<worker_ports::SessionRow, String>> {
        let keeper = self
            .keeper
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        match keeper {
            Some(keeper) => keeper.follow(session),
            None => Box::pin(futures::stream::once(std::future::ready(Err(
                "the daemon is starting".to_owned(),
            )))),
        }
    }

    fn open_session(
        &self,
        call: worker_ports::CallId,
        asked: worker_ports::OpenSession,
    ) -> futures::future::BoxFuture<
        '_,
        Result<worker_ports::SessionOpened, worker_ports::SessionRefusal>,
    > {
        let keeper = self
            .keeper
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        Box::pin(async move {
            match keeper {
                Some(keeper) => keeper.open_session(call, asked).await,
                None => Err(worker_ports::SessionRefusal::Unavailable {
                    why: "the daemon is starting".to_owned(),
                }),
            }
        })
    }

    fn list_inbox(
        &self,
        ended: bool,
    ) -> futures::future::BoxFuture<'_, worker_ports::Reply<Vec<worker_ports::Entry>>> {
        let keeper = self.held();
        Box::pin(async move {
            match keeper {
                Some(keeper) => keeper.list_inbox(ended).await,
                None => Ok(Vec::new()),
            }
        })
    }

    fn show_entry(
        &self,
        name: String,
    ) -> futures::future::BoxFuture<'_, worker_ports::Reply<worker_ports::EntryDetail>> {
        let keeper = self.held();
        Box::pin(async move {
            match keeper {
                Some(keeper) => keeper.show_entry(name).await,
                None => Err(no_such_entry(name)),
            }
        })
    }

    fn answer_entry(
        &self,
        call: worker_ports::CallId,
        name: String,
        answer: String,
    ) -> futures::future::BoxFuture<'_, worker_ports::Reply<worker_ports::EntryDone>> {
        let keeper = self.held();
        Box::pin(async move {
            match keeper {
                Some(keeper) => keeper.answer_entry(call, name, answer).await,
                None => Err(no_such_entry(name)),
            }
        })
    }

    fn stop_all(
        &self,
        call: worker_ports::CallId,
        with_agents: bool,
    ) -> futures::future::BoxFuture<'_, worker_ports::Reply<worker_ports::DaemonStopped>> {
        let keeper = self.held();
        Box::pin(async move {
            match keeper {
                Some(keeper) => keeper.stop_all(call, with_agents).await,
                None => Ok(worker_ports::DaemonStopped {
                    ended: 0,
                    running: 0,
                }),
            }
        })
    }

    fn transcript(
        &self,
        name: String,
    ) -> futures::future::BoxFuture<'_, worker_ports::Reply<worker_ports::Transcript>> {
        let keeper = self.held();
        Box::pin(async move {
            match keeper {
                Some(keeper) => keeper.transcript(name).await,
                None => Err(worker_ports::PersonFailure::Refused(
                    worker_ports::Refusal::NoSuchWorker { worker: name },
                )),
            }
        })
    }
}

/// Before the new core is there it has no entries.
fn no_such_entry(name: String) -> worker_ports::PersonFailure {
    worker_ports::PersonFailure::Refused(worker_ports::Refusal::NoSuchEntry { entry: name })
}

/// What the daemon says: that it serves, and the protocol it speaks.
pub fn serving_text() -> String {
    format!("serving, protocol {}", spoken())
}

/// How often a daemon whose bus has not been started yet looks for its address.
const LOOK_FOR_BUS: Duration = Duration::from_millis(250);

/// The address of the bus once the supervisor has written it.
async fn bus_address(fs: &dyn Fs, places: &Places) -> String {
    loop {
        if let Some(url) = endpoint_in(fs, &places.bus_dir()) {
            return url;
        }
        tokio::time::sleep(LOOK_FOR_BUS).await;
    }
}

/// Ends when the address the supervisor has recorded for the bus is no longer `url`. A bus whose port was taken by another between
/// the supervisor's look at it and the bus's own bind is started again on another port, and a client of the first address is deaf
/// for good: `async_nats` goes on trying the one address it was given. The daemon that finds its bus moved ends, and the
/// supervisor starts it again, with the address that is there.
async fn bus_moved(fs: &dyn Fs, places: &Places, url: &str) -> String {
    loop {
        tokio::time::sleep(LOOK_FOR_BUS).await;
        if let Some(now) = endpoint_in(fs, &places.bus_dir()).filter(|now| now != url) {
            return now;
        }
    }
}

/// Answers every request on [`HELLO`] until the client is closed.
async fn answer_hello(client: async_nats::Client) -> Result<(), Failure> {
    let failed = |e: &dyn std::fmt::Display| {
        boxed(NextError::DaemonFailed {
            why: format!("the bus: {e}"),
        })
    };
    let mut asked = client.subscribe(HELLO).await.map_err(|e| failed(&e))?;
    while let Some(message) = asked.next().await {
        if let Some(reply) = message.reply {
            let _ = client.publish(reply, serving_text().into()).await;
        }
    }
    Ok(())
}

/// Serves the daemon's calls on a loopback port of the system's choosing, and writes where, which certificate and which
/// key to the daemon's record, for its owner alone.
async fn serve_local(
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    person: Arc<dyn PersonKeeper>,
    sessions: Arc<SessionSwitch>,
) -> Result<LocalServer, Failure> {
    let failed = |why: String| boxed(NextError::DaemonFailed { why });
    // A certificate's window is the real time's: whoever dials checks it against the clock of the machine, whatever clock
    // the program runs on.
    let identity = local_tls::mint(
        &CertNames::dialing(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        SystemTime::now(),
        CERT_LIFETIME,
    )
    .map_err(|e| failed(e.to_string()))?;
    let cert = identity.public().clone();
    let entropy = os_entropy(Arc::clone(fs))().map_err(|e| failed(format!("its key: {e}")))?;
    let key = Token::from_bytes(entropy);
    // Every call but the health check passes the key's gate (local-serve's one gate) before a service sees it, so a
    // service added here checks no key of its own. The person's service is the one added: the agent's has a door of its own
    // under the run's key, and no call of the one is in the other.
    let server = LocalServer::builder(
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        identity,
        DigestVerifier::new(key.digest()),
    )
    .add_service(door_grpc::person_door(person))
    .add_service(door_grpc::session_door(sessions.clone()))
    .add_service(door_grpc::worker_door(sessions))
    .serve()
    .await
    .map_err(|e| failed(e.to_string()))?;
    seams.moments.reached(STARTING);
    let endpoint = local_record::parse_endpoint(&format!("https://{}", server.local_addr()))
        .map_err(|e| failed(e.to_string()))?;
    let record = Record {
        pid: std::process::id(),
        endpoint,
        cert,
        bearer: key,
        extra: (),
    };
    // Written whole or not at all: whoever waits for the file finds a record that reads.
    let record = bearer_token::Zeroizing::new(record.encode());
    places
        .write_private(fs.as_ref(), &places.daemon_record(), &record)
        .map_err(boxed)?;
    Ok(server)
}

/// The new core: its own file, its own keys and records, its own door. One-off requests open their sessions there.
async fn start_new_core(
    fs: &Arc<dyn Fs>,
    places: &Places,
    env: &EnvSnapshot,
    outside: &worker_ports::outside::Outside,
    sessions: &SessionSwitch,
) -> Result<(), Failure> {
    let entropy = os_entropy(Arc::clone(fs));
    // The runners of children are started beside the daemon, as `ctxloom-next session-runner`: the key is in the record that the daemon
    // wrote for the run, and the login is in the runner's environment by the names the program's adapter allows.
    let program = std::env::current_exe().map_err(|e| {
        boxed(NextError::ThisProgram {
            ext_err_txt: e.to_string(),
        })
    })?;
    let runners = daemon_node::runners::HostRunners::new(
        places.clone(),
        Arc::clone(fs),
        crate::real::runner_spawner(
            places.clone(),
            Arc::clone(fs),
            program,
            crate::real::copy_of(env),
        ),
    )
    .with_moments(Arc::clone(&outside.moments));
    let core = NewCore::start_with(
        NewCoreSettings {
            file: places.daemon_dir().join("sessions.db"),
            doors: places.session_doors_dir(),
            fs: Arc::clone(fs),
            entropy: Arc::new(move || entropy().map_err(|e| e.to_string())),
            making: Arc::new(
                ConfigMaking::new(Arc::clone(&outside.config))
                    .with_clock(Arc::clone(&outside.clock))
                    .asking(crate::asked::Where::of(fs, env, places.root())),
            ),
            held_retry: crate::runner::record::held_retry(),
            clock: Arc::clone(&outside.clock),
            // A settings file that cannot be read is told to the person by each request that needs it: here ctxloom's own choice stands.
            runner_wait: outside
                .config
                .times()
                .map_or(std::time::Duration::from_secs(30), |t| t.runner_wait),
            moments: Arc::clone(&outside.moments),
            files: Arc::new(TreeFiles::new(
                Arc::clone(&outside.trees),
                Arc::clone(fs),
                outside.layout.trees_dir(),
                worker_host::aside::setter(Arc::clone(fs), places.clone()),
                outside.config.ignored_rule(),
            )),
        },
        Arc::new(runners),
    )
    .await
    // [inferred] A new core that cannot start ends the daemon with it, the old core too: nobody is told that half of it serves. Said so.
    .map_err(|e| {
        boxed(NextError::DaemonFailed {
            why: format!(
                "the new core (sessions) could not be started, and the daemon ends with it: {e}"
            ),
        })
    })?
    .naming(Arc::clone(&outside.names))
    // The setting `stop.wait`, read when a stop is asked; a settings file that cannot be read is told by the commands that need it, and
    // here the default stands.
    .stopping_within({
        let config = Arc::clone(&outside.config);
        Arc::new(move || {
            config
                .times()
                .map_or(std::time::Duration::from_secs(10), |t| t.stop_wait)
        })
    });
    #[cfg(feature = "test-support")]
    crate::test_children::open(&core).await;
    sessions.fill(core.keeper());
    *sessions
        .workers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(core.worker_keeper());
    *sessions.core.lock().await = Some(core);
    Ok(())
}

/// Serves until told to end by a signal, and ends cleanly.
pub async fn serve(
    fs: Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    env: &EnvSnapshot,
) -> Result<(), Failure> {
    let signals = |e: std::io::Error| {
        boxed(NextError::DaemonFailed {
            why: format!("the signals: {e}"),
        })
    };
    let mut term = signal(SignalKind::terminate()).map_err(signals)?;
    let mut int = signal(SignalKind::interrupt()).map_err(signals)?;
    // Until the daemon on angzarr is there, the person's door answers as far as it is built: the settings and the roles.
    let sessions = Arc::new(SessionSwitch::default());
    let switch = Arc::new(
        Switch::new(InterimKeeper::new(Arc::clone(&fs), places.root()))
            .with_sessions(sessions.clone()),
    );
    let server = serve_local(&fs, places, seams, switch.clone(), sessions.clone()).await?;
    seams.moments.reached(SERVING);
    let keys = KeyFile::new(Arc::clone(&fs), &places.bus_key());
    let started: Arc<tokio::sync::Mutex<Option<Daemon>>> = Arc::default();
    let work = {
        let (fs, places, seams, env) = (
            Arc::clone(&fs),
            places.clone(),
            seams.clone(),
            real::copy_of(env),
        );
        let (switch, started, sessions) = (switch.clone(), started.clone(), sessions.clone());
        async move {
            let url = bus_address(fs.as_ref(), &places).await;
            let key: Token = keys.shared().map_err(boxed)?;
            // The daemon is of the bus at this address: a bus that is recorded elsewhere ends it (see `bus_moved`).
            let on_the_bus = async {
                // Connects in the background and goes on trying: a bus that is away is not the end of the daemon.
                let client = client_options(&key).connect(&url).await.map_err(|e| {
                    boxed(NextError::DaemonFailed {
                        why: format!("the bus: {e}"),
                    })
                })?;
                let hello = {
                    let client = client.clone();
                    // Its error is a `Failure`, which is not `Send`: it leaves the task as its words.
                    tokio::spawn(
                        async move { answer_hello(client).await.map_err(|e| e.to_string()) },
                    )
                };
                wait_for_bus(&client).await;
                places
                    .make_dir(fs.as_ref(), &places.daemon_dir())
                    .map_err(boxed)?;
                // The runners' door: a key for each run that lives, made when the run is wished and ended with it.
                let entropy = os_entropy(Arc::clone(&fs));
                let door = Arc::new(runner_door::RunDoorKeys::new(
                    Arc::clone(&fs),
                    places.runner_doors_dir(),
                    Arc::new(move || entropy().map_err(|e| e.to_string())),
                    std::process::id(),
                ));
                let outside = real::outside(&fs, &places, &seams, &env, door.clone())?;
                start_new_core(&fs, &places, &env, &outside, &sessions).await?;
                let settings = Settings {
                    file: places.daemon_dir().join("store.db"),
                    nats: client,
                    outside,
                    door,
                    held_retry: crate::runner::record::held_retry(),
                };
                let daemon = Daemon::start(settings)
                    .await
                    .map_err(|e| boxed(NextError::DaemonFailed { why: e.to_string() }))?;
                switch.fill(daemon.keeper());
                *started.lock().await = Some(daemon);
                let ended = hello
                    .await
                    .map_err(|e| boxed(NextError::DaemonFailed { why: e.to_string() }))?;
                ended.map_err(|why| boxed(NextError::DaemonFailed { why }))
            };
            tokio::select! {
                done = on_the_bus => done,
                moved = bus_moved(fs.as_ref(), &places, &url) => Err(boxed(NextError::DaemonFailed {
                    why: format!("the bus moved from {url} to {moved}"),
                })),
            }
        }
    };
    let outcome = tokio::select! {
        result = work => result,
        _ = term.recv() => Ok(()),
        _ = int.recv() => Ok(()),
    };
    // The record goes first: nobody is told of a daemon that is ending.
    let _ = fs.remove_file(&places.daemon_record());
    if let Some(daemon) = started.lock().await.take() {
        daemon.shutdown(GRACE).await;
    }
    if let Some(core) = sessions.core.lock().await.take() {
        core.shutdown(GRACE).await;
    }
    server
        .stop_within(GRACE)
        .await
        .map_err(|e| boxed(NextError::DaemonFailed { why: e.to_string() }))?;
    outcome
}
