//! The real tree: the pages of docs/intent, the crates of next/ and their sources, and the files of next/gates. The only place that reads
//! a file.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Kind};

use crate::handlers::Source;
use crate::programs::THE_DESCRIPTION;

/// The repository's root: this crate lies at `next/crates/root/bin/next-gates`.
pub fn root() -> PathBuf {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().nth(5).unwrap_or(here).to_path_buf()
}

pub fn fs() -> io::Result<Arc<dyn Fs>> {
    let os = os::host();
    Ok(Arc::new(file_system::Os::new(os, &root())?))
}

fn names(fs: &dyn Fs, dir: &Path, kind: Kind) -> io::Result<Vec<String>> {
    let mut found: Vec<String> = (fs.read_dir(dir)?.into_iter())
        .filter(|entry| entry.kind == kind)
        .map(|entry| entry.name.to_string_lossy().into_owned())
        .collect();
    found.sort();
    Ok(found)
}

/// The text of each part's page, by part: `docs/intent/<part>/<part>-design.md`, for each folder of docs/intent that has one.
pub fn pages(fs: &dyn Fs) -> io::Result<BTreeMap<String, String>> {
    let base = root().join("docs/intent");
    let mut found = BTreeMap::new();
    for part in names(fs, &base, Kind::Dir)? {
        let page = base.join(&part).join(format!("{part}-design.md"));
        if let Ok(text) = fs.read_to_string(&page) {
            found.insert(part, text);
        }
    }
    Ok(found)
}

/// The directory of each crate of next/ (`next/crates/<ring>/<role>/<crate>`), by its name.
pub fn crates(fs: &dyn Fs) -> io::Result<BTreeMap<String, PathBuf>> {
    let base = root().join("next/crates");
    let mut found = BTreeMap::new();
    for ring in names(fs, &base, Kind::Dir)? {
        for role in names(fs, &base.join(&ring), Kind::Dir)? {
            for name in names(fs, &base.join(&ring).join(&role), Kind::Dir)? {
                found.insert(name.clone(), base.join(&ring).join(&role).join(name));
            }
        }
    }
    Ok(found)
}

fn rust_files(fs: &dyn Fs, dir: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for name in names(fs, dir, Kind::Dir)? {
        rust_files(fs, &dir.join(name), found)?;
    }
    for name in names(fs, dir, Kind::File)? {
        if name.ends_with(".rs") && !name.ends_with(".test.rs") {
            found.push(dir.join(name));
        }
    }
    Ok(())
}

/// The sources of a crate that are not tests: everything under `src` but `*.test.rs`.
pub fn sources(fs: &dyn Fs, krate: &Path) -> io::Result<Vec<Source>> {
    let mut files = Vec::new();
    rust_files(fs, &krate.join("src"), &mut files)?;
    let top = root();
    files
        .into_iter()
        .map(|path| {
            Ok(Source {
                text: fs.read_to_string(&path)?,
                path: path
                    .strip_prefix(&top)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned(),
            })
        })
        .collect()
}

/// Whether a crate has a `proto` folder that declares a component (a file with `io.angzarr.v1.component`).
pub fn declares_components(fs: &dyn Fs, krate: &Path) -> io::Result<bool> {
    let mut protos = Vec::new();
    proto_files(fs, &krate.join("proto"), &mut protos)?;
    for path in protos {
        if fs
            .read_to_string(&path)?
            .contains("io.angzarr.v1.component")
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn proto_files(fs: &dyn Fs, dir: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    if fs.read_dir(dir).is_err() {
        return Ok(());
    }
    for name in names(fs, dir, Kind::Dir)? {
        proto_files(fs, &dir.join(name), found)?;
    }
    for name in names(fs, dir, Kind::File)? {
        if name.ends_with(".proto") {
            found.push(dir.join(name));
        }
    }
    Ok(())
}

/// A file of next/gates.
pub fn gate_file(name: &str) -> PathBuf {
    root().join("next/gates").join(name)
}

/// Writes a file of next/gates (what a run with `NEXT_GATES_WRITE` set does, for a person to read before committing).
pub fn write_gate_file(fs: &dyn Fs, name: &str, text: &str) -> io::Result<()> {
    fs.write_atomic(
        &gate_file(name),
        text.as_bytes(),
        file_system::Perms::KeepOr(os::Mode::FILE),
    )
}

/// Every `.rs` file and every `Cargo.toml` under `next/crates`, and the files of the description of a program, with its path from the repository's root, for the check that a program
/// stays in its adapter. A `target` folder is not looked into.
pub fn program_files(fs: &dyn Fs) -> io::Result<Vec<Source>> {
    let top = root();
    let mut files = Vec::new();
    all_files(fs, &top.join("next/crates"), &mut files)?;
    files.extend(THE_DESCRIPTION.iter().map(|file| top.join(file)));
    files
        .into_iter()
        .map(|path| {
            Ok(Source {
                text: fs.read_to_string(&path)?,
                path: path
                    .strip_prefix(&top)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned(),
            })
        })
        .collect()
}

fn all_files(fs: &dyn Fs, dir: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for name in names(fs, dir, Kind::Dir)? {
        if name != "target" {
            all_files(fs, &dir.join(name), found)?;
        }
    }
    for name in names(fs, dir, Kind::File)? {
        if name.ends_with(".rs") || name == "Cargo.toml" {
            found.push(dir.join(name));
        }
    }
    Ok(())
}
