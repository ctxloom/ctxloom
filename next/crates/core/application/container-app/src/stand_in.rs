//! A proxy's adapter that is made of nothing, and the ports of a way out that remember what they were given, for the tests of what is
//! built on the seam.

use std::sync::Arc;

use container_ports::fakes::{FakeRecords, FakeReleases, FakeRunFiles};
use container_ports::{
    ArchiveMember, Connection, Limits, Outcome, PlanFile, Proxies, ProxyAdapter, ProxyError,
    ProxyNeeds, ProxyPlan, ReleasePin,
};

use crate::{WayPorts, WaySettings};

/// The checksum that the stand-in's program has.
pub const PROGRAM_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

pub struct StandIn;

impl ProxyAdapter for StandIn {
    fn name(&self) -> &'static str {
        "stand-in"
    }

    fn version(&self) -> &'static str {
        "0.1"
    }

    fn release(&self) -> ReleasePin {
        ReleasePin {
            url: "https://example.invalid/stand-in.tar.gz",
            archive_sha256: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            program: ArchiveMember {
                path: "stand-in/prog",
                name: "prog",
                sha256: PROGRAM_SHA,
            },
            licence: ArchiveMember {
                path: "stand-in/LICENSE",
                name: "LICENSE.txt",
                sha256: "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            },
        }
    }

    fn containerfile(&self) -> String {
        "FROM scratch\n".to_owned()
    }

    fn plan(
        &self,
        needs: &ProxyNeeds,
        weakened: container_ports::Control,
    ) -> Result<ProxyPlan, ProxyError> {
        if let Some(entry) = needs.own.keys().next() {
            return Err(ProxyError::EntryNotUnderstood {
                proxy: "stand-in".into(),
                entry: entry.clone(),
            });
        }
        Ok(ProxyPlan {
            files: vec![PlanFile {
                name: "config".into(),
                text: format!(
                    "listen {}:{} deny {} sites {:?} weakened {}",
                    needs.listen,
                    needs.port,
                    needs.deny_ranges.join(","),
                    needs.sites,
                    weakened.is_some()
                ),
            }],
            inside: "/etc/stand-in".into(),
            command: vec!["--go".into()],
            ready: "READY".into(),
            limits: Limits {
                memory_mb: 256,
                cpus: 1,
                pids: 256,
            },
            url: format!("http://{}:{}", needs.listen, needs.port),
        })
    }

    fn verify(
        &self,
        needs: &ProxyNeeds,
        weakened: container_ports::Control,
        read_back: &[PlanFile],
    ) -> Result<(), ProxyError> {
        let meant = self.plan(needs, weakened)?.files;
        match meant.iter().find(|f| !read_back.contains(f)) {
            Some(file) => Err(ProxyError::FileDiffers {
                proxy: "stand-in".into(),
                file: file.name.clone(),
            }),
            None => Ok(()),
        }
    }

    /// A line is `ID HOST PORT allowed|refused|failed`.
    fn connections(&self, log: &str) -> Vec<Connection> {
        log.lines()
            .filter_map(|line| {
                let words: Vec<&str> = line.split_whitespace().collect();
                let [id, host, port, outcome] = words[..] else {
                    return None;
                };
                Some(Connection {
                    id: id.into(),
                    server_address: host.into(),
                    server_port: port.parse().ok(),
                    peer_address: None,
                    transport: "tcp",
                    protocol: None,
                    start: "t".into(),
                    end: None,
                    outcome: match outcome {
                        "allowed" => Outcome::Allowed,
                        "refused" => Outcome::Refused,
                        _ => Outcome::Failed,
                    },
                    error_type: None,
                    bytes_in: None,
                    bytes_out: None,
                })
            })
            .collect()
    }

    fn cannot(&self) -> Vec<&'static str> {
        Vec::new()
    }
}

/// The fakes of a way out, kept for a test to look into.
pub struct Fakes {
    pub files: Arc<FakeRunFiles>,
    pub releases: Arc<FakeReleases>,
    pub records: Arc<FakeRecords>,
    pub images: Arc<container_ports::fakes::FakeRecordedImages>,
}

pub fn way() -> (WayPorts, Fakes) {
    let fakes = Fakes {
        files: Arc::new(FakeRunFiles::default()),
        releases: Arc::new(FakeReleases::default()),
        records: Arc::new(FakeRecords::default()),
        images: Arc::new(container_ports::fakes::FakeRecordedImages::default()),
    };
    let ports = WayPorts {
        proxies: Proxies::new(vec![Arc::new(StandIn)], "stand-in"),
        files: fakes.files.clone(),
        releases: fakes.releases.clone(),
        records: fakes.records.clone(),
        images: fakes.images.clone(),
        settings: WaySettings::default(),
        image_prefix: "ctxloom-next-proxy".to_owned(),
        base_tag: crate::OWN_BASE_TAG.to_owned(),
    };
    (ports, fakes)
}
