//! The daemon: it starts the new core (`daemon-node`: its store, its workers, its policies and reactors, the answers to the runners),
//! serves the person's door over it, says "serving" at a health check, and goes on serving until it is told to end. It ends cleanly when
//! it is told to.
//!
//! - It is a local TLS server (`local-serve`): a loopback port of the system's choosing, a certificate of its own, a key
//!   of its own. Where it is, the certificate and the key are in its record (`Places::daemon_record`), written for its
//!   owner alone once it serves. The standard `grpc.health.v1` service is beside whatever else it serves, open to a caller
//!   with no key and reporting nothing but "serving".
//! - The new core is started first, by the daemon itself and with nothing else running beside it: no program is waited for.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use crate::entropy::os_entropy;
use bearer_token::Token;
use daemon_node::new_core::{NewCore, NewCoreSettings};
use daemon_node::tree_files::TreeFiles;
use file_system::Fs;
use local_record::Record;
use local_serve::{DigestVerifier, LocalServer};
use local_tls::CertNames;
use process_env::EnvSnapshot;
use tokio::signal::unix::{signal, SignalKind};
use worker_host::Places;
use worker_ports::{Moment, PersonKeeper, SessionKeeper, WorkerKeeper};

use crate::error::{boxed, Failure, NextError};
use crate::keeper::PersonDoor;
use crate::real;
use crate::seams::Seams;
use crate::session_making::ConfigMaking;

/// The moment at which the daemon is bound and has not yet said where: a scenario holds it here to keep a daemon from serving.
pub const STARTING: Moment = Moment::new("daemon-starting");

/// The moment at which the daemon has written its record: it serves.
pub const SERVING: Moment = Moment::new("daemon-serving");

/// How long a certificate of the daemon holds. [inferred] A year: the daemon makes a new one at each start.
const CERT_LIFETIME: Duration = Duration::from_secs(366 * 24 * 60 * 60);

/// How long the calls that are open are given to end when the daemon is told to end.
const GRACE: Duration = Duration::from_secs(5);

/// Serves the daemon's calls on a loopback port of the system's choosing, and writes where, which certificate and which
/// key to the daemon's record, for its owner alone.
async fn serve_local(
    fs: &Arc<dyn Fs>,
    places: &Places,
    seams: &Seams,
    person: Arc<dyn PersonKeeper>,
    sessions: Arc<dyn SessionKeeper>,
    workers: Arc<dyn WorkerKeeper>,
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
    .add_service(door_grpc::session_door(sessions))
    .add_service(door_grpc::worker_door(workers))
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

/// The new core: its own file, its own keys and records, its own door. The person's workers and one-off requests open their sessions there.
async fn start_new_core(
    fs: &Arc<dyn Fs>,
    places: &Places,
    env: &EnvSnapshot,
    outside: &worker_ports::outside::Outside,
) -> Result<NewCore, Failure> {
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
                    // A one-off request whose role runs in a container is put where the image of its program is; one's own worker and a
                    // child are refused there, with the reason.
                    .placing(containers_placing(fs, places, env))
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
    // [inferred] A new core that cannot start ends the daemon with it: nobody is told that half of it serves. Said so.
    .map_err(|e| {
        // DAEMON-STORE-001: a record that a newer build wrote is told in the program's own words, not in the store's code.
        match e.downcast::<angzarr_embedded::angzarr_ports::StoreError>() {
            Ok(store) => match *store {
                angzarr_embedded::angzarr_ports::StoreError::NewerThanBuild { applied, build } => {
                    boxed(NextError::StoreNewerThanBuild { applied, build })
                }
                other => not_started(&other),
            },
            Err(e) => not_started(&e),
        }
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
    Ok(core)
}

/// Where an agent in a container is put: by the containers of this machine as the settings name them.
fn containers_placing(
    fs: &Arc<dyn Fs>,
    places: &Places,
    env: &EnvSnapshot,
) -> Arc<dyn crate::session_making::Placing> {
    // The project's folder matters for building an image, which a start never does.
    let folder = env.cwd().unwrap_or_else(|_| places.root().to_owned());
    match crate::container::containers_of((fs, places, env), folder) {
        Ok(containers) => Arc::new(crate::container::ContainerPlacing(containers)),
        Err(e) => Arc::new(crate::container::NoContainers(crate::messages::say(&*e))),
    }
}

/// The new core could not be started, and the daemon ends with it.
fn not_started(why: &dyn std::fmt::Display) -> Failure {
    boxed(NextError::DaemonFailed {
        why: format!(
            "the new core (sessions) could not be started, and the daemon ends with it: {why}"
        ),
    })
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
    places
        .make_dir(fs.as_ref(), &places.daemon_dir())
        .map_err(boxed)?;
    let outside = real::outside(&fs, places, seams, env)?;
    let core = start_new_core(&fs, places, env, &outside).await?;
    let person = Arc::new(PersonDoor::new(
        Arc::clone(&fs),
        places.root(),
        core.keeper(),
        Arc::new(core.libraries()),
    ));
    let server = match serve_local(
        &fs,
        places,
        seams,
        person,
        core.keeper(),
        core.worker_keeper(),
    )
    .await
    {
        Ok(server) => server,
        Err(failure) => {
            core.shutdown(GRACE).await;
            return Err(failure);
        }
    };
    seams.moments.reached(SERVING);
    tokio::select! {
        _ = term.recv() => {},
        _ = int.recv() => {},
    }
    // The record goes first: nobody is told of a daemon that is ending.
    let _ = fs.remove_file(&places.daemon_record());
    core.shutdown(GRACE).await;
    server
        .stop_within(GRACE)
        .await
        .map_err(|e| boxed(NextError::DaemonFailed { why: e.to_string() }))
}
