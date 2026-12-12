//! The adapters under the station's ports.

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use file_system::{Fs, Perms};
use os::Mode;
use site_station::{Admission, Clock, EndpointFile, EndpointRecord, Usage};

/// The directory under a site's home that holds the station's files.
pub const STATION_DIR: &str = "station";

/// The endpoint file's name.
const ENDPOINT_FILE: &str = "endpoint";

/// Where the endpoint of the station of the site at `home` is published.
pub fn endpoint_path(home: &Path) -> PathBuf {
    home.join(STATION_DIR).join(ENDPOINT_FILE)
}

/// The endpoint file on disk, mode 0600 under a directory only its user
/// reads, replaced whole.
pub struct FileEndpoint {
    fs: Arc<dyn Fs>,
    home: PathBuf,
    /// What this station published, so it takes away only that: a successor that has
    /// published to the same path since keeps its own endpoint.
    published: Option<String>,
}

impl FileEndpoint {
    pub fn new(fs: Arc<dyn Fs>, home: &Path) -> FileEndpoint {
        FileEndpoint {
            fs,
            home: home.to_path_buf(),
            published: None,
        }
    }
}

impl EndpointFile for FileEndpoint {
    fn publish(&mut self, record: &EndpointRecord) -> Result<(), String> {
        let path = endpoint_path(&self.home);
        if let Some(dir) = path.parent() {
            self.fs
                .create_dir_all(dir, Mode::from_bits(0o700))
                .map_err(|e| e.to_string())?;
        }
        let text = record.to_text();
        self.fs
            .write_atomic(&path, text.as_bytes(), Perms::Exact(Mode::from_bits(0o600)))
            .map_err(|e| e.to_string())?;
        self.published = Some(text);
        Ok(())
    }

    /// Delete the file only while it still names this station's address: a station that was
    /// superseded or lost has a successor, which published its own port (a port is held by one
    /// listener at a time) to the same path.
    fn retract(&mut self) {
        let Some(own) = self.published.take() else {
            return;
        };
        let path = endpoint_path(&self.home);
        if self.fs.read_to_string(&path).is_ok_and(|held| held == own) {
            let _ = self.fs.remove_file(&path);
        }
    }
}

/// The process's own monotonic clock.
pub struct ProcessClock(Instant);

impl ProcessClock {
    pub fn new() -> ProcessClock {
        ProcessClock(Instant::now())
    }
}

impl Default for ProcessClock {
    fn default() -> ProcessClock {
        ProcessClock::new()
    }
}

impl Clock for ProcessClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// The stop the verb's loop is asked about: raised by the signals it was
/// made to hear (SIGTERM and SIGINT in the verb), heard on a runtime of its
/// own that lives as long as this does, as the supervisor's is.
pub struct StopOnSignal {
    flag: Arc<AtomicBool>,
    _runtime: Option<tokio::runtime::Runtime>,
}

impl StopOnSignal {
    /// Hear the signals `signals` makes (called inside the listener's
    /// runtime, so the process's default for each of `heard` is gone from now
    /// on), raising the flag on the first of `heard`.
    pub fn listening(
        signals: impl FnOnce() -> std::io::Result<os::Signals>,
        heard: &'static [os::Signal],
    ) -> Result<StopOnSignal, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let flag = Arc::new(AtomicBool::new(false));
        let signals = {
            let _entered = runtime.enter();
            signals().map_err(|e| e.to_string())?
        };
        runtime.spawn(hear_stop(signals, heard, Arc::clone(&flag)));
        Ok(StopOnSignal {
            flag,
            _runtime: Some(runtime),
        })
    }

    /// A stop nothing raises: what stands when the process cannot listen for
    /// its signals (said), so a SIGTERM ends it as it would any process.
    pub fn never() -> StopOnSignal {
        StopOnSignal {
            flag: Arc::new(AtomicBool::new(false)),
            _runtime: None,
        }
    }

    pub fn requested(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// Wait for the first of `heard`, and raise `flag`. A signal the set holds
/// but `heard` does not is let pass.
async fn hear_stop(mut signals: os::Signals, heard: &'static [os::Signal], flag: Arc<AtomicBool>) {
    loop {
        let signal = signals.recv().await;
        if heard.contains(&signal) {
            flag.store(true, Ordering::SeqCst);
            return;
        }
    }
}

/// The station's loopback listener: bound to `127.0.0.1` alone, never
/// `0.0.0.0` (D-tls-scope), on a port the OS picks. Each client is put to the
/// [`Admission`] and, refused or done, closed. The count of those connected
/// is what the station reads as use.
pub struct Listener {
    port: u16,
    connected: Arc<AtomicUsize>,
    _stop: Arc<AtomicBool>,
}

impl Listener {
    /// Bind and serve on a thread of its own.
    pub fn bind(admission: Arc<dyn Admission>) -> std::io::Result<Listener> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let port = listener.local_addr()?.port();
        let connected = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (count, quit) = (Arc::clone(&connected), Arc::clone(&stop));
        std::thread::Builder::new()
            .name("ctxloom-station-listener".to_string())
            .spawn(move || {
                for stream in listener.incoming() {
                    if quit.load(Ordering::SeqCst) {
                        return;
                    }
                    let Ok(mut stream) = stream else { continue };
                    count.fetch_add(1, Ordering::SeqCst);
                    let opening = read_opening(&mut stream);
                    // Admitted or not, nothing is served here yet: the hook
                    // service is S20's.
                    let _ = admission.admit(&opening);
                    count.fetch_sub(1, Ordering::SeqCst);
                }
            })?;
        Ok(Listener {
            port,
            connected,
            _stop: stop,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// What the station reads as use: a client is connected.
    pub fn usage(&self) -> Connected {
        Connected(Arc::clone(&self.connected))
    }
}

/// Whether any client of the listener is connected. A client counts only while its opening is
/// being read (at most a second), and nothing is served on the connection yet, so until the hook
/// service (S20) the station is almost never "in use" and its idle exit fires after the idle
/// bound whatever the clients do.
pub struct Connected(Arc<AtomicUsize>);

impl Usage for Connected {
    fn in_use(&self) -> bool {
        self.0.load(Ordering::SeqCst) > 0
    }
}

/// The first bytes a client sends, within a second.
fn read_opening(stream: &mut TcpStream) -> Vec<u8> {
    use std::io::Read as _;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let mut opening = [0u8; 256];
    match stream.read(&mut opening) {
        Ok(n) => opening[..n].to_vec(),
        Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
            Vec::new()
        }
        Err(_) => Vec::new(),
    }
}

/// Whether something answers at `record`.
pub fn probe(record: &EndpointRecord) -> bool {
    let Ok(ip) = record.host.parse::<std::net::IpAddr>() else {
        return false;
    };
    TcpStream::connect_timeout(&SocketAddr::new(ip, record.port), Duration::from_secs(1)).is_ok()
}
