//! The release is taken by its checksum or not at all. `curl` is a stand-in that copies a prepared archive; `tar` is the machine's own.

#![allow(
    clippy::disallowed_methods,
    reason = "the test looks at what real programs (the stand-in curl, tar) left on the disk of its own temporary tree, as it lies there"
)]

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use container_ports::{ArchiveMember, ProxyError, ReleasePin, Releases};
use file_system::{Fs, Rooted};
use run_within::{run_within, Spec, Within};
use sha2::{Digest, Sha256};

use super::{hex, HostReleases};

struct Lab {
    fs: Arc<Rooted>,
    bin: PathBuf,
    archive: PathBuf,
    pin: ReleasePin,
}

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

impl Lab {
    /// A release of two members, an archive of it, and a `curl` that puts the archive where it is told.
    fn new(program: &[u8], licence: &[u8]) -> Lab {
        let fs = Arc::new(Rooted::temp().unwrap());
        let made = fs.real_path(&os::fixture("/")).unwrap();
        let tree = made.join("tree/rel");
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join("prog"), program).unwrap();
        std::fs::write(tree.join("LICENSE"), licence).unwrap();
        let archive = made.join("rel.tar.gz");
        let spec = Spec::new("tar").args([
            OsString::from("-czf"),
            archive.clone().into(),
            "-C".into(),
            made.join("tree").into(),
            "rel".into(),
        ]);
        let outcome = run_within(&spec, &Within::new(std::time::Duration::from_secs(60))).unwrap();
        assert!(outcome.status.unwrap().success());
        let sum = |bytes: &[u8]| leak(hex(&Sha256::digest(bytes)));
        let pin = ReleasePin {
            url: "https://example.invalid/rel.tar.gz",
            archive_sha256: sum(&std::fs::read(&archive).unwrap()),
            program: ArchiveMember {
                path: "rel/prog",
                name: "prog",
                sha256: sum(program),
            },
            licence: ArchiveMember {
                path: "rel/LICENSE",
                name: "LICENSE.txt",
                sha256: sum(licence),
            },
        };
        let bin = made.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        Lab {
            fs,
            bin,
            archive,
            pin,
        }
    }

    fn curl(&self, body: &str) {
        fixture_program::install_program(
            &*self.fs,
            &os::fixture("/bin/curl"),
            &format!("#!/bin/sh\n{body}\n"),
        )
        .unwrap();
    }

    /// A `curl` that finds `--output FILE` and puts the prepared archive there.
    fn good_curl(&self) {
        self.curl(&format!(
            "while [ $# -gt 0 ]; do if [ \"$1\" = --output ]; then cp '{}' \"$2\"; fi; shift; done",
            self.archive.display()
        ));
    }

    fn releases(&self, machine: &'static str) -> HostReleases {
        let path = format!("{}:/usr/bin:/bin", self.bin.display());
        HostReleases::on(
            self.fs.clone(),
            os::fixture("/scratch"),
            path.into(),
            machine,
        )
    }

    fn kept(&self) -> Vec<String> {
        let dir = self
            .fs
            .real_path(&os::fixture("/"))
            .unwrap()
            .join("scratch");
        let mut found = Vec::new();
        let mut stack = vec![dir];
        while let Some(d) = stack.pop() {
            for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                match entry.path().is_dir() {
                    true => stack.push(entry.path()),
                    false => found.push(entry.path().display().to_string()),
                }
            }
        }
        found
    }
}

#[test]
fn the_release_whose_checksums_are_the_pins_is_put_into_a_directory_to_build_from() {
    let lab = Lab::new(b"the program", b"the licence");
    lab.good_curl();
    let fetched = lab
        .releases("x86_64")
        .fetch(&lab.pin, "FROM scratch\n")
        .unwrap();
    assert_eq!(
        std::fs::read(fetched.dir.join("prog")).unwrap(),
        b"the program"
    );
    assert_eq!(
        std::fs::read(fetched.dir.join("LICENSE.txt")).unwrap(),
        b"the licence"
    );
    assert_eq!(
        std::fs::read_to_string(&fetched.containerfile).unwrap(),
        "FROM scratch\n"
    );
    assert_eq!(fetched.containerfile, fetched.dir.join("Containerfile"));
    // What was fetched and opened is not kept beside the image's files.
    assert!(
        lab.kept().iter().all(|p| p.contains("/image/")),
        "{:?}",
        lab.kept()
    );
}

#[test]
fn an_archive_that_is_not_the_pinned_one_is_refused_and_nothing_of_it_is_kept() {
    let lab = Lab::new(b"the program", b"the licence");
    lab.curl("while [ $# -gt 0 ]; do if [ \"$1\" = --output ]; then echo another > \"$2\"; fi; shift; done");
    let refused = lab.releases("x86_64").fetch(&lab.pin, "x").unwrap_err();
    let ProxyError::ChecksumDiffers {
        what,
        expected,
        found,
    } = refused
    else {
        panic!("{refused:?}");
    };
    assert_eq!(what, lab.pin.url);
    assert_eq!(expected, lab.pin.archive_sha256);
    assert_ne!(found, expected);
    assert!(lab.kept().is_empty(), "{:?}", lab.kept());
}

#[test]
fn a_member_that_is_not_the_pinned_one_is_refused_though_the_archive_is() {
    let lab = Lab::new(b"the program", b"the licence");
    lab.good_curl();
    let mut pin = lab.pin;
    pin.program.sha256 = "0".repeat(64).leak();
    let refused = lab.releases("x86_64").fetch(&pin, "x").unwrap_err();
    assert!(
        matches!(refused, ProxyError::ChecksumDiffers { ref what, .. } if what == "rel/prog"),
        "{refused:?}"
    );
    assert!(lab.kept().is_empty(), "{:?}", lab.kept());
}

#[test]
fn a_fetch_that_fails_says_why_and_keeps_nothing() {
    let lab = Lab::new(b"p", b"l");
    lab.curl("echo 'could not resolve host' >&2; exit 6");
    let refused = lab.releases("x86_64").fetch(&lab.pin, "x").unwrap_err();
    assert!(
        matches!(refused, ProxyError::FetchFailed { ref ext_err_txt, .. } if ext_err_txt.contains("could not resolve host")),
        "{refused:?}"
    );
    assert!(lab.kept().is_empty());
}

#[test]
fn the_fetch_is_only_over_https_and_only_to_a_file() {
    let lab = Lab::new(b"p", b"l");
    let log = lab
        .fs
        .real_path(&os::fixture("/"))
        .unwrap()
        .join("curl.args");
    lab.curl(&format!("echo \"$*\" > '{}'; exit 1", log.display()));
    let _ = lab.releases("x86_64").fetch(&lab.pin, "x");
    let said = std::fs::read_to_string(log).unwrap();
    assert!(said.contains("--proto =https"), "{said}");
    assert!(said.contains("--proto-redir =https"), "{said}");
    assert!(said.contains("--fail"), "{said}");
    assert!(said.starts_with("--disable "), "{said}");
    assert!(said.contains("--max-filesize 52428800"), "{said}");
    assert!(
        said.trim_end()
            .ends_with("https://example.invalid/rel.tar.gz"),
        "{said}"
    );
}

#[test]
fn the_other_kind_of_machine_gets_no_file_at_all() {
    let lab = Lab::new(b"p", b"l");
    lab.curl("echo called > /dev/null; exit 1");
    let refused = lab.releases("aarch64").fetch(&lab.pin, "x").unwrap_err();
    assert_eq!(
        refused,
        ProxyError::OtherMachine {
            proxy: "prog".to_owned(),
            machine: "aarch64".to_owned()
        }
    );
    // Not a directory was made, and curl was not called.
    assert!(lab.kept().is_empty());
}
