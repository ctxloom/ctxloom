//! A stand-in container runtime: a `podman` that runs without administrator's rights, logs each command line it is given and what
//! environment it was run in, and answers as a runtime would. A box that it is asked to run does what the test says by the network
//! that the box is on, and does it on this machine: the script that the box would run is run here, so what it reaches is what a box
//! with that wall would reach. No image is built and no container is made.

use std::path::{Path, PathBuf};

/// What a box reaches, by its network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaches {
    /// Only a box on the default network reaches the machine: the wall holds.
    OnlyWithoutTheWall,
    /// Every box does: the wall has a hole.
    Everything,
    /// None does: nothing can be judged.
    Nothing,
}

/// The program's text.
pub fn script(reaches: Reaches, log: &Path, env: &Path) -> String {
    let (walled, default) = match reaches {
        Reaches::OnlyWithoutTheWall => (0, 1),
        Reaches::Everything => (1, 1),
        Reaches::Nothing => (0, 0),
    };
    format!(
        r#"echo "$*" >> '{log}'
env | sort > '{env}'
case "$1" in
 info) echo true;;
 build) echo 'STEP 1: FROM base'; echo 'COMMIT';;
 image) echo '[{{"Id":"aa11bb22","RepoTags":["localhost/t:1"],"Created":"2026-12-29T00:00:00Z","Size":621305109,"Config":{{"Labels":{{"io.ctxloom.next.image":"agent"}}}}}}]';;
 images) echo aa11bb22;;
 network) case "$2" in
   inspect) case "$3" in *-open) dns=true;; *) dns=false;; esac
     echo '[{{"internal":true,"dns_enabled":'$dns',"subnets":[{{"subnet":"10.89.5.0/24","gateway":"10.89.5.1"}}]}}]';;
 esac;;
 create)
   # What a box is made with is kept, for the start that follows to run.
   net=default
   for a in "$@"; do case "$a" in --network=none) net=none;; --network=*) net=closed;; esac; done
   script=""
   for a in "$@"; do script="$a"; done
   echo "$net" > '{env}.net'
   printf '%s' "$script" > '{env}.script';;
 inspect) echo '["PATH=/usr/bin","HOME=/tmp"]';;
 start)
   net=$(cat '{env}.net')
   script=$(cat '{env}.script')
   case "$net" in
     none) echo '2.1.334 (Claude Code)';;
     closed) if [ {walled} = 1 ]; then sh -c "$script"; else echo done; fi;;
     default) if [ {default} = 1 ]; then sh -c "$script"; else echo done; fi;;
   esac;;
esac
exit 0"#,
        log = log.display(),
        env = env.display(),
    )
}

/// Puts the stand-in as `podman` in `dir`, which the program is to find on its `PATH`; the log of its command lines and the environment
/// it saw are beside it, in `dir`'s parent, as `podman.log` and `podman.env`. Returns the log's path.
pub fn install(dir: &Path, reaches: Reaches) -> std::io::Result<PathBuf> {
    let beside = dir.parent().unwrap_or(dir);
    let (log, env) = (beside.join("podman.log"), beside.join("podman.env"));
    std::fs::create_dir_all(dir)?;
    let fs = file_system::Os::new(os::host(), Path::new("/"))
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    fixture_program::install_program(&fs, &dir.join("podman"), &script(reaches, &log, &env))?;
    Ok(log)
}
