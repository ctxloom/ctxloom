//! The session runner's process (session-runner design, step R4; ruling D7:
//! a hidden verb of the ctxloom binary): it dials the daemon that spawned
//! it, attaches with its bootstrap token, is handed its launch context,
//! starts the engine and drives it through runner-core's machine, and
//! records what the engine says through its own `Record`.

mod engine;
mod held;
mod link;
mod machine;
mod process;
mod up;
mod upward;

pub use process::{run, Locate, RunnerArgs, Unhosted};
pub use up::record_of;

pub(crate) use engine::post_cited;
pub(crate) use link::{attach_run, offering, Unlinked, DIAL_TIMEOUT};

use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use file_system::Os;
use process_env::EnvSnapshot;

/// The runner verb's arguments, as [`crate::daemon::ProcessHosts`] gives
/// them.
#[derive(clap::Parser, Debug)]
#[command(name = "ctxloom runner", about = None, long_about = None)]
struct RunnerCli {
    #[arg(long)]
    endpoint: String,
    #[arg(long)]
    cert: String,
    #[arg(long)]
    bootstrap: PathBuf,
    #[arg(long)]
    run: String,
    #[arg(long)]
    session: String,
    #[arg(long)]
    engine: String,
    #[arg(long)]
    transcripts: Option<String>,
}

/// The runner verb (ruling D7: hidden, run by the daemon alone): `args`
/// from the verb on. Its exit code: 0 once its engine has ended for good,
/// 1 when it could not host it, 2 when its arguments do not read. What it
/// says goes to its stderr, the runner's log.
pub fn main(args: Vec<OsString>, env: &Arc<EnvSnapshot>) -> u8 {
    use clap::Parser as _;
    let say = |line: String| {
        let _ = writeln!(std::io::stderr(), "ctxloom runner: {line}");
    };
    let cli = match RunnerCli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            say(e.to_string());
            return 2;
        }
    };
    let host = os::host();
    let fs: Arc<dyn file_system::Fs> = match env.cwd().and_then(|cwd| Os::new(host.clone(), &cwd)) {
        Ok(fs) => Arc::new(fs),
        Err(why) => Arc::new(Os::without_cwd(host, why)),
    };
    // Its engine runs in a memory-capped scope of its own: a runaway meets
    // its cap and dies alone, and the runner and the daemon go on.
    let launcher = Arc::new(crate::engine_scope::placed_by_env(
        host_launcher::HostLauncher::default().searching(Arc::clone(&fs)),
        (Arc::clone(&fs), env),
        Arc::new(move |line: &str| say(line.to_string())),
    ));
    let args = RunnerArgs {
        endpoint: cli.endpoint,
        cert: cli.cert,
        bootstrap: cli.bootstrap,
        run: cli.run,
        session: cli.session,
        engine: cli.engine,
        transcripts: cli.transcripts,
    };
    let program = &crate::program::running().name;
    let offer = crate::daemon::runner_offer_of(env);
    // The daemon that serves, found as a hook finds it: its discovery file, for as long as the
    // runner lives and whichever daemon is the one now.
    let locate: Locate = {
        let env = Arc::clone(env);
        Arc::new(move || {
            crate::daemon::hook_daemon_serving(&env).map(|found| (found.endpoint, found.cert))
        })
    };
    match run(&*fs, &args, &offer, program, launcher, locate, say) {
        Ok(()) => 0,
        Err(Unhosted::Unaccepted { read, said }) => {
            say(format!(
                "the daemon does not accept what this runner offers ({read:?}): {said}"
            ));
            1
        }
        Err(unhosted) => {
            say(format!("{unhosted:?}"));
            1
        }
    }
}
