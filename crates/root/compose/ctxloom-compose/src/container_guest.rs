//! What a contained child needs to reach ctxloom from inside its container,
//! judged at the launch so a child that could never start its MCP server or
//! reach the daemon is refused there with a coded finding, never found out
//! mid-turn (the engine dies with "MCP tool ... not found").
//!
//! The guest binary is the static ctxloom the install puts beside the daemon's
//! own: the image carries no ctxloom, and the host's dynamic one needs a newer
//! libc than the image has.

use std::io::Read;
use std::path::Path;

use file_system::{Fs, Open};

use crate::error::LibError;

/// The guest binary's file name beside the daemon's own program: the name
/// `just install` gives the static build it installs (the `install` recipe
/// writes the same name).
pub const GUEST_FILE: &str = "ctxloom-guest";

/// Where the guest binary is, for the daemon running `exe`: beside it.
pub fn guest_beside(exe: &Path) -> Option<std::path::PathBuf> {
    exe.parent().map(|dir| dir.join(GUEST_FILE))
}

/// How much of the binary's head is read to find its program headers.
const HEAD: u64 = 64 * 1024;
const PT_INTERP: u32 = 3;
const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;

/// Whether the guest binary at `path` is a static executable, which runs in
/// any image whatever its libc.
pub fn check(fs: &dyn Fs, path: &Path) -> Result<(), LibError> {
    let unusable = || LibError::ContainerGuestUnusable {
        path: path.display().to_string(),
    };
    let mut head = Vec::new();
    fs.open(path, Open::Read)
        .and_then(|file| file.take(HEAD).read_to_end(&mut head))
        .map_err(|_| unusable())?;
    is_static_elf(&head).then_some(()).ok_or_else(unusable)
}

/// Whether `head`, the start of a file, is a little-endian ELF64 with a
/// complete program header table naming no interpreter: nothing for a loader
/// to find in the image.
pub fn is_static_elf(head: &[u8]) -> bool {
    let word = |at: usize, len: usize| head.get(at..at + len);
    let le = |at: usize, len: usize| {
        word(at, len).map(|b| {
            b.iter()
                .rev()
                .fold(0_u64, |n, byte| n << 8 | u64::from(*byte))
        })
    };
    let (Some(magic), Some(class), Some(data)) = (word(0, 4), head.get(4), head.get(5)) else {
        return false;
    };
    if magic != ELF_MAGIC || *class != ELFCLASS64 || *data != ELFDATA2LSB {
        return false;
    }
    let (Some(offset), Some(size), Some(count)) = (le(0x20, 8), le(0x36, 2), le(0x38, 2)) else {
        return false;
    };
    if size < 4 || count == 0 {
        return false;
    }
    (0..count).all(|i| {
        let at = usize::try_from(offset + i * size).ok();
        at.and_then(|at| le(at, 4))
            .is_some_and(|kind| kind != u64::from(PT_INTERP))
    })
}

/// Whether a child that dials `endpoint` from inside a container could never
/// reach the daemon: it is a TCP endpoint on the host's loopback, which in
/// the container is the container's own. A socket path, another host name or
/// something that is not an endpoint is not this check's to refuse.
pub fn daemon_unreachable_from(endpoint: &str) -> bool {
    let Some((scheme, rest)) = endpoint.split_once("://") else {
        return false;
    };
    if scheme != "http" && scheme != "https" {
        return false;
    }
    let host = match rest.strip_prefix('[') {
        Some(bracketed) => bracketed.split_once(']').map(|(host, _)| host),
        None => rest.rsplit_once(':').map(|(host, _)| host),
    };
    host.is_some_and(|host| host == "localhost" || host == "::1" || host.starts_with("127."))
}

/// A minimal static x86-64 ELF64 executable (one `PT_LOAD`, a body that
/// exits 0): what a launch test needs a guest binary to be, without building
/// one.
#[cfg(any(test, feature = "test-support"))]
pub fn static_elf() -> Vec<u8> {
    const LOAD: u64 = 0x40_0000;
    const BODY: [u8; 12] = [
        0x31, 0xff, // xor edi, edi
        0xb8, 0x3c, 0, 0, 0, // mov eax, 60 (exit)
        0x0f, 0x05, // syscall
        0x90, 0x90, 0x90,
    ];
    let total = 64 + 56 + BODY.len() as u64;
    let mut elf = Vec::new();
    elf.extend_from_slice(&ELF_MAGIC);
    elf.extend_from_slice(&[ELFCLASS64, ELFDATA2LSB, 1, 0]);
    elf.extend_from_slice(&[0; 8]);
    elf.extend_from_slice(&2_u16.to_le_bytes()); // ET_EXEC
    elf.extend_from_slice(&0x3e_u16.to_le_bytes()); // x86-64
    elf.extend_from_slice(&1_u32.to_le_bytes());
    elf.extend_from_slice(&(LOAD + 64 + 56).to_le_bytes()); // entry
    elf.extend_from_slice(&64_u64.to_le_bytes()); // phoff
    elf.extend_from_slice(&0_u64.to_le_bytes()); // shoff
    elf.extend_from_slice(&0_u32.to_le_bytes());
    elf.extend_from_slice(&64_u16.to_le_bytes()); // ehsize
    elf.extend_from_slice(&56_u16.to_le_bytes()); // phentsize
    elf.extend_from_slice(&1_u16.to_le_bytes()); // phnum
    elf.extend_from_slice(&[0; 6]);
    elf.extend_from_slice(&1_u32.to_le_bytes()); // PT_LOAD
    elf.extend_from_slice(&5_u32.to_le_bytes()); // R+X
    elf.extend_from_slice(&0_u64.to_le_bytes());
    elf.extend_from_slice(&LOAD.to_le_bytes());
    elf.extend_from_slice(&LOAD.to_le_bytes());
    elf.extend_from_slice(&total.to_le_bytes());
    elf.extend_from_slice(&total.to_le_bytes());
    elf.extend_from_slice(&0x1000_u64.to_le_bytes());
    elf.extend_from_slice(&BODY);
    elf
}

#[cfg(test)]
#[path = "container_guest.test.rs"]
mod tests;
