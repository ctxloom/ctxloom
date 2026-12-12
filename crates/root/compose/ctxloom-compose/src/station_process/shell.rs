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
}

impl FileEndpoint {
    pub fn new(fs: Arc<dyn Fs>, home: &Path) -> FileEndpoint {
        FileEndpoint {
            fs,
            home: home.to_path_buf(),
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
        self.fs
            .write_atomic(
                &path,
                record.to_text().as_bytes(),
                Perms::Exact(Mode::from_bits(0o600)),
            )
            .map_err(|e| e.to_string())
    }

    fn retract(&mut self) {
        let _ = self.fs.remove_file(&endpoint_path(&self.home));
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

/// The stop the verb's loop is asked about: stub, named, until the process
/// hears its signals (the runner's are async). Nothing sets it.
pub struct NeverStopped;

impl NeverStopped {
    pub fn requested(&self) -> bool {
        false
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

/// Whether any client of the listener is connected.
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
