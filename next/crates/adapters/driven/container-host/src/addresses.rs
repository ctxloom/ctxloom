//! The machine's own addresses, as its network cards have them.

use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;

use container_ports::{MachineAddresses, RuntimeError};
use file_system::Fs;

use crate::routes;

/// Where the kernel lists the routes of the machine.
const ROUTES: &str = "/proc/net/route";

pub struct HostAddresses {
    fs: Arc<dyn Fs>,
}

impl HostAddresses {
    pub fn new(fs: Arc<dyn Fs>) -> HostAddresses {
        HostAddresses { fs }
    }
}

impl MachineAddresses for HostAddresses {
    fn routes(&self) -> Result<Vec<String>, RuntimeError> {
        // Where there is no such file and this is not a Linux, there is no route to read, and none is left out. On a Linux the file is
        // always there: a table that cannot be read is not "no routes", for a range that is left out may be a network that is in use.
        match self.fs.read_to_string(Path::new(ROUTES)) {
            Ok(text) => Ok(routes::ranges(&text)),
            Err(e) if !cfg!(target_os = "linux") && e.kind() == std::io::ErrorKind::NotFound => {
                Ok(Vec::new())
            }
            Err(e) => Err(RuntimeError::Machine {
                what: "read the routes of the machine".to_owned(),
                ext_err_txt: e.to_string(),
            }),
        }
    }

    fn ipv4(&self) -> Result<Vec<Ipv4Addr>, RuntimeError> {
        let mut cards: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: `getifaddrs` fills `cards` with a list that it owns, which `freeifaddrs` below gives back; nothing else holds it.
        if unsafe { libc::getifaddrs(&raw mut cards) } != 0 {
            return Err(RuntimeError::Machine {
                what: "list the addresses of the machine".to_owned(),
                ext_err_txt: std::io::Error::last_os_error().to_string(),
            });
        }
        let mut found = Vec::new();
        let mut card = cards;
        while !card.is_null() {
            // SAFETY: `card` is an element of the list `getifaddrs` made, which lives until `freeifaddrs`.
            let entry = unsafe { &*card };
            if let Some(address) = ipv4_of(entry) {
                found.push(address);
            }
            card = entry.ifa_next;
        }
        // SAFETY: `cards` is the list that `getifaddrs` made, and nothing refers to it any more.
        unsafe { libc::freeifaddrs(cards) };
        found.sort();
        found.dedup();
        Ok(found)
    }
}

/// The IPv4 address of a card that is up and is not the loopback.
fn ipv4_of(card: &libc::ifaddrs) -> Option<Ipv4Addr> {
    let up = u32::try_from(libc::IFF_UP).ok()?;
    let loopback = u32::try_from(libc::IFF_LOOPBACK).ok()?;
    if card.ifa_flags & up == 0 || card.ifa_flags & loopback != 0 || card.ifa_addr.is_null() {
        return None;
    }
    // SAFETY: `ifa_addr` is not null, and a socket address starts with its family.
    let family = i32::from(unsafe { (*card.ifa_addr).sa_family });
    if family != libc::AF_INET {
        return None;
    }
    // SAFETY: the family says that this is an IPv4 address, which is a `sockaddr_in`.
    let address = unsafe { &*card.ifa_addr.cast::<libc::sockaddr_in>() };
    let address = Ipv4Addr::from(u32::from_be(address.sin_addr.s_addr));
    (!address.is_loopback() && !address.is_unspecified()).then_some(address)
}

#[cfg(test)]
#[path = "addresses.test.rs"]
mod tests;
