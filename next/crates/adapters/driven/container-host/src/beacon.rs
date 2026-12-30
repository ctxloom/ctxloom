//! The check's own service: it listens on every address of the machine, and keeps each word that a connection brought. That the
//! service heard a word is the proof that an attempt got through; nothing that a box says is.

use std::collections::BTreeSet;
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use container_ports::{Beacon, Beacons, RuntimeError};

/// How long a connection has to say its word, and how much of it is read.
const WORD_WITHIN: Duration = Duration::from_secs(2);
const WORD_BYTES: u64 = 64;

pub struct HostBeacons;

struct Listening {
    port: u16,
    heard: Arc<Mutex<BTreeSet<String>>>,
    over: Arc<AtomicBool>,
    connected: Arc<AtomicUsize>,
    thread: Option<JoinHandle<()>>,
}

impl Beacons for HostBeacons {
    fn start(&self) -> Result<Box<dyn Beacon>, RuntimeError> {
        let machine = |e: std::io::Error| RuntimeError::Machine {
            what: "listen on the machine for the check".to_owned(),
            ext_err_txt: e.to_string(),
        };
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(machine)?;
        let port = listener.local_addr().map_err(machine)?.port();
        let heard = Arc::new(Mutex::new(BTreeSet::new()));
        let over = Arc::new(AtomicBool::new(false));
        let connected = Arc::new(AtomicUsize::new(0));
        let thread = {
            let (heard, over, connected) = (
                Arc::clone(&heard),
                Arc::clone(&over),
                Arc::clone(&connected),
            );
            std::thread::spawn(move || serve(&listener, &heard, &over, &connected))
        };
        Ok(Box::new(Listening {
            port,
            heard,
            over,
            connected,
            thread: Some(thread),
        }))
    }
}

/// Takes each connection in turn, until the beacon is over.
fn serve(
    listener: &TcpListener,
    heard: &Mutex<BTreeSet<String>>,
    over: &AtomicBool,
    connected: &AtomicUsize,
) {
    for stream in listener.incoming() {
        if over.load(Ordering::SeqCst) {
            return;
        }
        let Ok(mut stream) = stream else { continue };
        connected.fetch_add(1, Ordering::SeqCst);
        let _ = stream.set_read_timeout(Some(WORD_WITHIN));
        let mut word = String::new();
        let _ = (&mut stream).take(WORD_BYTES).read_to_string(&mut word);
        let word = word.trim();
        if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric()) {
            if let Ok(mut heard) = heard.lock() {
                heard.insert(word.to_owned());
            }
        }
    }
}

impl Beacon for Listening {
    fn connected(&self) -> usize {
        self.connected.load(Ordering::SeqCst)
    }

    fn port(&self) -> u16 {
        self.port
    }

    fn heard(&self) -> BTreeSet<String> {
        self.heard.lock().map(|h| h.clone()).unwrap_or_default()
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.over.store(true, Ordering::SeqCst);
        // A connection to itself wakes the thread that waits in `accept`, which then sees that it is over.
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)),
            WORD_WITHIN,
        );
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
#[path = "beacon.test.rs"]
mod tests;
