//! One runner process, from its start to its engine's end: it reads and
//! removes its bootstrap token, dials and attaches, starts its engine as
//! the launch context says, and carries what passes between the daemon and
//! the machine until the engine has ended for good.

use std::path::PathBuf;
use std::sync::Arc;

use file_system::Fs;
use local_record::PublicCert;
use run_ports::{ChildEngine, Engine as _, RunnerLauncher};
use runs_application::Identity;

use super::engine::ChildHalf;
use super::link::{self, Unlinked};
use super::machine;

/// What a runner is started with (design 2.4): where the daemon listens and
/// the certificate it answers with, the file its one-time bootstrap token
/// is in, whom it hosts, the engine, and where that engine keeps its
/// transcripts. No secret is in its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerArgs {
    pub endpoint: String,
    /// The daemon's certificate (`PublicCert::to_base64`).
    pub cert: String,
    pub bootstrap: PathBuf,
    /// The run, and its session, as UUID text.
    pub run: String,
    pub session: String,
    pub engine: String,
    pub transcripts: Option<String>,
}

/// Why a runner did not host its engine.
#[derive(Debug)]
pub enum Unhosted {
    /// Its bootstrap token, its certificate or its ids do not read.
    Unreadable(String),
    /// No engine of that name is composed.
    NoEngine(String),
    /// The daemon was not reached.
    Undialed(String),
    /// The daemon did not attach it.
    Unattached(String),
    /// The daemon refused its offer: a daemon of another build that does not
    /// accept the packages this runner speaks (the refusal's code and args).
    /// `read` is what the runner makes of it: a daemon older than the runner
    /// is waited for, one that cannot lift it ends the runner's session.
    Unaccepted {
        read: daemon_api_contract::RunnerOfferRead,
        said: String,
    },
    /// The launch context does not read as a launch.
    Unlaunchable(String),
}

fn uuid(text: &str) -> Result<angzarr_embedded::v1::Uuid, Unhosted> {
    let parsed =
        uuid::Uuid::parse_str(text).map_err(|e| Unhosted::Unreadable(format!("{text}: {e}")))?;
    Ok(angzarr_embedded::v1::Uuid {
        value: parsed.as_bytes().to_vec().into(),
    })
}

/// The child half of the engine `name`, composed as a launch's are: it is
/// started from the launch the daemon made, so no setting of its own is read.
fn child_engine(name: &str, program: &str) -> Result<Arc<dyn ChildEngine>, Unhosted> {
    let claude = engine_claude::Claude::calling(program);
    if claude.name() == name {
        return Ok(Arc::new(claude));
    }
    let opencode = engine_opencode::Opencode::calling(program);
    if opencode.name() == name {
        return Ok(Arc::new(opencode));
    }
    Err(Unhosted::NoEngine(name.to_string()))
}

/// The launch context `wire` as the machine takes it: driven, its grant and
/// restart policy the defaults (the daemon restarts its children itself
/// meanwhile), its outage settings the daemon's, or the defaults of an
/// older daemon that sent none.
fn context_of(
    wire: &daemon_proto::runner::LaunchContext,
    engine: &dyn ChildEngine,
) -> Result<runner_core::LaunchContext, Unhosted> {
    let unlaunchable = |why: String| Unhosted::Unlaunchable(why);
    let lifted: daemon_proto::v1::Launch = wire
        .launch
        .as_ref()
        .map(daemon_proto::lift)
        .transpose()
        .map_err(|e| unlaunchable(format!("{e:?}")))?
        .ok_or_else(|| unlaunchable("no launch".to_string()))?;
    let launch = daemon_api_contract::launch::from_wire(&lifted)
        .ok_or_else(|| unlaunchable("a launch of no known kind".to_string()))?;
    Ok(runner_core::LaunchContext {
        launch,
        face: runner_core::Face::Driven,
        one_turn: wire.one_turn,
        grant: runner_core::Grant::default(),
        restart: runner_core::RestartPolicy {
            mode: runner_core::RestartMode::Never,
            max: 0,
            window: std::time::Duration::ZERO,
            backoff_first: std::time::Duration::ZERO,
            backoff_max: std::time::Duration::ZERO,
        },
        outage: outage_of(wire.outage.as_ref()),
        resume_note: wire.resume_note_path.clone(),
        // The id the engine was told to start or resume: its report must
        // name it, or the run fails (an engine that names its own is held to
        // none).
        expected_session: wire
            .child
            .as_ref()
            .and_then(|child| expected_session(engine, child)),
    })
}

/// The session `engine`'s report must name for the child `spec` (wire): the
/// id it resumes, else the id set at its start; none for an engine that
/// names its own sessions.
fn expected_session(
    engine: &dyn ChildEngine,
    spec: &daemon_proto::runner::ChildSpec,
) -> Option<String> {
    if engine.names_own_session() {
        return None;
    }
    spec.resume.clone().or_else(|| spec.session_id.clone())
}

/// The outage settings the daemon sent; the defaults for none, or for a
/// setting it left out.
fn outage_of(sent: Option<&daemon_proto::runner::OutageSettings>) -> runner_core::Outage {
    let default = runner_core::Outage::default();
    let seconds = |of: &Option<daemon_proto::google::protobuf::Duration>, or| {
        of.as_ref().map_or(or, |d| {
            std::time::Duration::new(
                u64::try_from(d.seconds).unwrap_or(0),
                u32::try_from(d.nanos).unwrap_or(0),
            )
        })
    };
    match sent {
        Some(sent) => runner_core::Outage {
            notice_after: seconds(&sent.notice_after, default.notice_after),
            grace: seconds(&sent.grace, default.grace),
        },
        None => default,
    }
}

/// What the daemon's refusal `status` of the runner's attach is: its offer
/// refused (by the revision), or any other failure to attach.
fn unattached(status: &tonic::Status) -> Unhosted {
    let called = daemon_client::called("Attach", status);
    let error = daemon_api_client::CallError::from(called);
    let read = match &error {
        daemon_api_client::CallError::Refused(rejection) => {
            daemon_api_contract::runner_reads(rejection)
        }
        _ => None,
    };
    match read {
        Some(read) => Unhosted::Unaccepted {
            read,
            said: error.to_string(),
        },
        None => Unhosted::Unattached(status.message().to_string()),
    }
}

/// What a runner needs to find its daemon again and attach to it: who it is attached as and what
/// it offers, where to look for the daemon that serves, and what it holds of the daemon's
/// absence.
struct Redial {
    session: String,
    attach_key: String,
    offer: daemon_proto::Packages,
    locate: Locate,
    outage: machine::Outage,
}

impl Redial {
    /// One try at attaching again, as attach number `attach`: the daemon `locate` finds, dialed
    /// and attached with the key the first attach was answered.
    async fn once(&self, attach: u64) -> Result<link::Attached, Unlinked> {
        let (endpoint, cert) =
            (self.locate)().ok_or_else(|| Unlinked::Unreached("no daemon serves".to_string()))?;
        let channel = local_dial::pinned_channel(
            &endpoint,
            &cert,
            link::DIAL_TIMEOUT,
            local_record::Keepalive::default(),
        )
        .await
        .map_err(|e| Unlinked::Unreached(coded_diagnostic::Diagnostic::code(&e).to_string()))?;
        let channel = link::offering(channel, &self.offer)
            .ok_or_else(|| Unlinked::Unreached("the offer is not header text".to_string()))?;
        let held = self.outage.state();
        link::reattach(channel, &self.attach_key, &self.session, (attach, held)).await
    }
}

/// Serve `attached`, then each attach `dialing` makes after it, for as long as the machine takes
/// input: the daemon's death is the runner's outage, not its end.
async fn stay_attached(
    attached: link::Attached,
    dialing: Redial,
    (current, inputs): (Arc<link::Current>, std::sync::mpsc::Sender<machine::Input>),
) {
    let dialing = Arc::new(dialing);
    let serving = {
        let inputs = inputs.clone();
        move |attached: link::Attached| {
            current.set(
                attached.channel.clone(),
                attached.attach_key.clone(),
                attached.up.clone(),
            );
            link::orders(
                attached.channel,
                attached.attach_key,
                attached.down,
                inputs.clone(),
            )
        }
    };
    let dial = move |attach: u64| {
        let dialing = Arc::clone(&dialing);
        async move { dialing.once(attach).await }
    };
    link::keep_attached(
        attached,
        dial,
        serving,
        daemon_api_client::Backoff::for_deadline(daemon_api_client::CHILD_DEFAULT_WAIT),
        inputs,
    )
    .await;
}

/// Where the daemon that serves is now: its endpoint and the certificate it answers with, none
/// while no daemon does. A runner whose daemon died asks it to find the next.
pub type Locate = Arc<dyn Fn() -> Option<(String, PublicCert)> + Send + Sync>;

/// Host the engine `args` name until it has ended for good. `program` is
/// the ctxloom binary the engine's callbacks run; `say` is the runner's log.
/// A daemon that dies is the runner's outage, not its end: the runner keeps its
/// engine and attaches again to the daemon `locate` finds, under the key its first
/// attach was answered.
pub fn run(
    fs: &dyn Fs,
    args: &RunnerArgs,
    offer: &daemon_proto::Packages,
    program: &str,
    launcher: Arc<dyn RunnerLauncher>,
    locate: Locate,
    say: impl Fn(String) + Send + 'static,
) -> Result<(), Unhosted> {
    let bootstrap = fs
        .read_to_string(&args.bootstrap)
        .map_err(|e| Unhosted::Unreadable(format!("{}: {e}", args.bootstrap.display())))?;
    // Spent at the first attach: nothing of it is left at rest.
    let _ = fs.remove_file(&args.bootstrap);
    let cert = PublicCert::from_base64(&args.cert)
        .map_err(|e| Unhosted::Unreadable(format!("the certificate: {e:?}")))?;
    let who = Identity {
        run: uuid(&args.run)?,
        session: uuid(&args.session)?,
        incarnation: 0,
        harp: String::new(),
        depth: 0,
    };
    let child = child_engine(&args.engine, program)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Unhosted::Undialed(e.to_string()))?;
    runtime.block_on(async move {
        let channel = local_dial::pinned_channel(
            &args.endpoint,
            &cert,
            link::DIAL_TIMEOUT,
            local_record::Keepalive::default(),
        )
        .await
        .map_err(|e| Unhosted::Undialed(coded_diagnostic::Diagnostic::code(&e).to_string()))?;
        let channel = link::offering(channel, offer)
            .ok_or_else(|| Unhosted::Undialed("the offer is not header text".to_string()))?;
        let attached = link::attach(channel.clone(), bootstrap.trim(), &args.session)
            .await
            .map_err(|unlinked| match unlinked {
                Unlinked::Attach(status) => unattached(&status),
                Unlinked::NoWelcome => Unhosted::Unattached("no welcome".to_string()),
                Unlinked::Dismissed(why) => Unhosted::Unattached(format!("dismissed: {why}")),
                Unlinked::Unreached(why) => Unhosted::Undialed(why),
            })?;
        let context = context_of(&attached.context, &*child)?;
        let spec = attached
            .context
            .child
            .clone()
            .map(crate::daemon::child_spec_of)
            .ok_or_else(|| Unhosted::Unlaunchable("no child spec".to_string()))?;
        let (inputs, machine_inputs) = std::sync::mpsc::channel();
        let (up, from_machine) = tokio::sync::mpsc::unbounded_channel();
        let engine = ChildHalf {
            child,
            spec,
            launcher,
            inputs: inputs.clone(),
            control: None,
        };
        let outage = machine::Outage::default();
        let machine = std::thread::spawn({
            let outage = outage.clone();
            move || machine::run(context, engine, machine_inputs, up, outage)
        });
        let current = Arc::new(link::Current::new(
            channel.clone(),
            attached.attach_key.clone(),
            attached.up.clone(),
        ));
        let (control, answers) = tokio::sync::mpsc::channel(64);
        tokio::spawn(link::forward(answers, Arc::clone(&current)));
        let dialing = Redial {
            session: args.session.clone(),
            attach_key: attached.attach_key.clone(),
            offer: offer.clone(),
            locate,
            outage,
        };
        let orders = tokio::spawn(stay_attached(
            attached,
            dialing,
            (Arc::clone(&current), inputs),
        ));
        link::upward(
            current,
            who,
            args.transcripts.clone(),
            control,
            from_machine,
            say,
        )
        .await;
        orders.abort();
        let _ = machine.join();
        Ok(())
    })
}

#[cfg(test)]
#[path = "process.test.rs"]
mod tests;
