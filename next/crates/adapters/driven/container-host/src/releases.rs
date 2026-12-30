//! A proxy's released program, fetched by the checksum that was read and by none other. `curl` fetches the archive (only over https, to
//! a file); `tar` opens the two members that are named; each is compared with its pin before anything of it is kept. Nothing of it is run
//! here: the program runs only in its own closed box.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use container_ports::{ArchiveMember, Fetched, ProxyError, ReleasePin, Releases};
use file_system::{Fs, Perms};
use os::Mode;
use run_within::{run_within, Spec, Within};
use sha2::{Digest, Sha256};

/// How long the fetch of the archive may take.
const FETCH_WITHIN: Duration = Duration::from_secs(600);
/// How long the opening of the archive may take.
const OPEN_WITHIN: Duration = Duration::from_secs(120);

/// Names a directory for each fetch of one process.
static FETCHES: AtomicU64 = AtomicU64::new(0);

pub struct HostReleases {
    fs: Arc<dyn Fs>,
    /// Where the directories of fetches are made.
    scratch: PathBuf,
    /// The `PATH` that `curl` and `tar` are found by; nothing else of the caller's environment reaches them.
    path: OsString,
    /// The kind of machine this is, as Rust names it: the pin is for `x86_64` alone.
    machine: &'static str,
}

impl HostReleases {
    pub fn new(fs: Arc<dyn Fs>, scratch: PathBuf, path: OsString) -> HostReleases {
        HostReleases::on(fs, scratch, path, std::env::consts::ARCH)
    }

    /// For a machine of another kind than this one, which a test says.
    pub fn on(
        fs: Arc<dyn Fs>,
        scratch: PathBuf,
        path: OsString,
        machine: &'static str,
    ) -> HostReleases {
        HostReleases {
            fs,
            scratch,
            path,
            machine,
        }
    }

    fn run(
        &self,
        program: &str,
        args: &[OsString],
        within: Duration,
        what: &str,
    ) -> Result<(), ProxyError> {
        let spec = Spec::new(program)
            .args(args)
            .envs([(OsString::from("PATH"), self.path.clone())]);
        let fetch = |why: String| ProxyError::FetchFailed {
            what: what.to_owned(),
            ext_err_txt: why,
        };
        let outcome = run_within(&spec, &Within::new(within)).map_err(|e| fetch(e.to_string()))?;
        match outcome.status {
            Some(status) if status.success() => Ok(()),
            Some(_) => Err(fetch(
                String::from_utf8_lossy(&outcome.stderr).trim().to_owned(),
            )),
            None => Err(fetch("it did not end in time".to_owned())),
        }
    }

    fn io(&self, what: &str, path: &Path, e: &std::io::Error) -> ProxyError {
        ProxyError::FetchFailed {
            what: format!("{what} {}", path.display()),
            ext_err_txt: e.to_string(),
        }
    }

    /// The member `member`, opened from the archive into `extract` and compared with its pin.
    fn member(&self, extract: &Path, member: &ArchiveMember) -> Result<Vec<u8>, ProxyError> {
        let path = extract.join(member.path);
        let bytes = self
            .fs
            .read(&path)
            .map_err(|e| self.io("read", &path, &e))?;
        check(member.path, member.sha256, &bytes)?;
        Ok(bytes)
    }

    fn fetch_into(
        &self,
        dir: &Path,
        pin: &ReleasePin,
        containerfile: &str,
    ) -> Result<Fetched, ProxyError> {
        let archive = dir.join("archive.tar.gz");
        let extract = dir.join("opened");
        let context = dir.join("image");
        for made in [&extract, &context] {
            self.fs
                .create_dir_all(made, Mode::DIR)
                .map_err(|e| self.io("make", made, &e))?;
        }
        let real = |p: &Path| self.fs.real_path(p).map_err(|e| self.io("find", p, &e));
        self.run(
            "curl",
            &[
                // First, as curl wants it: no `.curlrc` of the person's, which could name a proxy or another place to fetch from.
                "--disable".into(),
                "--fail".into(),
                "--max-filesize".into(),
                "52428800".into(),
                "--silent".into(),
                "--show-error".into(),
                "--location".into(),
                "--proto".into(),
                "=https".into(),
                "--proto-redir".into(),
                "=https".into(),
                "--max-time".into(),
                "600".into(),
                "--output".into(),
                real(dir)?.join("archive.tar.gz").into(),
                pin.url.into(),
            ],
            FETCH_WITHIN,
            pin.url,
        )?;
        let bytes = self
            .fs
            .read(&archive)
            .map_err(|e| self.io("read", &archive, &e))?;
        check(pin.url, pin.archive_sha256, &bytes)?;
        self.run(
            "tar",
            &[
                "-xzf".into(),
                real(&archive)?.into(),
                "-C".into(),
                real(&extract)?.into(),
                "--no-same-owner".into(),
                "--no-same-permissions".into(),
                pin.program.path.into(),
                pin.licence.path.into(),
            ],
            OPEN_WITHIN,
            "the archive",
        )?;
        let program = self.member(&extract, &pin.program)?;
        let licence = self.member(&extract, &pin.licence)?;
        let put = |name: &str, bytes: &[u8], mode: u32| {
            let path = context.join(name);
            self.fs
                .write_atomic(&path, bytes, Perms::Exact(Mode::from_bits(mode)))
                .map_err(|e| self.io("write", &path, &e))
        };
        put(pin.program.name, &program, 0o755)?;
        put(pin.licence.name, &licence, 0o644)?;
        put("Containerfile", containerfile.as_bytes(), 0o644)?;
        Ok(Fetched {
            dir: real(&context)?,
            containerfile: real(&context.join("Containerfile"))?,
        })
    }
}

/// The bytes are the file that the pin names, or nothing of them is kept.
fn check(what: &str, expected: &str, bytes: &[u8]) -> Result<(), ProxyError> {
    let found = hex(&Sha256::digest(bytes));
    if found == expected {
        return Ok(());
    }
    Err(ProxyError::ChecksumDiffers {
        what: what.to_owned(),
        expected: expected.to_owned(),
        found,
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Releases for HostReleases {
    fn fetch(&self, pin: &ReleasePin, containerfile: &str) -> Result<Fetched, ProxyError> {
        // The pin is the checksum of the file for x86-64 Linux. The other file, for ARM, has its checksum in the makers' certificate and
        // has not been compared with a build: it is not taken.
        if self.machine != "x86_64" {
            return Err(ProxyError::OtherMachine {
                proxy: pin.program.name.to_owned(),
                machine: self.machine.to_owned(),
            });
        }
        let n = FETCHES.fetch_add(1, Ordering::Relaxed);
        let dir = self
            .scratch
            .join(format!("release-{}-{n}", std::process::id()));
        let made = self.fetch_into(&dir, pin, containerfile);
        // What the archive and its opening left goes, whatever came of it; the image's directory goes when its build is done.
        if made.is_err() {
            let _ = self.fs.remove_dir_all(&dir);
        } else {
            let _ = self.fs.remove_dir_all(&dir.join("opened"));
            let _ = self.fs.remove_file(&dir.join("archive.tar.gz"));
        }
        made
    }
}

#[cfg(test)]
#[path = "releases.test.rs"]
mod tests;
