//! smokescreen, as its makers released it, behind the seam of the way out (ISO-NET-005): the program of version 1.0.1 for Linux, by the
//! checksum that was read (`research/smokescreen-source.md`); its two files for a run, written from ctxloom's own words and read back
//! to be what was meant; its log, in ctxloom's words.
//!
//! `[inferred]` The two files are written as JSON, which is YAML (the program's readers take it), so that what was written can be read
//! back and compared exactly with what was meant, with no YAML reader of ours.

use container_ports::Control;
use container_ports::{
    ArchiveMember, Connection, Limits, Outcome, PlanFile, ProxyAdapter, ProxyError, ProxyNeeds,
    ProxyPlan, ReleasePin, Sites,
};
use std::collections::HashMap;

use serde_json::{json, Value};

/// The name that a setting gives it.
const NAME: &str = "smokescreen";
/// The version of the released program.
const VERSION: &str = "1.0.1";
/// Where the box sees its two files.
const INSIDE: &str = "/etc/smokescreen";
/// The program's own option for a control run, where the private ranges are allowed. Never in a plan that is not that, and not in the
/// program that people use.
#[cfg(feature = "test-support")]
const ALLOW_PRIVATE: &str = "--unsafe-allow-private-ranges";

/// How many tunnels may be open at once: 256, and in the attack suite's control none that a run could reach.
fn tunnel_limit(control: Control) -> u32 {
    #[cfg(feature = "test-support")]
    if control == Some(container_ports::Weakening::NoTunnelLimit) {
        return 100_000;
    }
    let _ = control;
    256
}

/// The adapter.
pub struct Smokescreen;

impl Smokescreen {
    /// The two documents of a run, as the adapter means them.
    fn documents(needs: &ProxyNeeds, weakened: Control) -> [(&'static str, Value); 2] {
        let config = json!({
            "ip": needs.listen.to_string(),
            "port": needs.port,
            "network": "ip4",
            "allow_missing_role": true,
            "deny_ranges": needs.deny_ranges,
            "idle_timeout": "15m",
            "exit_timeout": "5s",
            "read_header_timeout": "10s",
            "connect_timeout": "10s",
            "dns_timeout": "5s",
            "max_concurrent_connect_tunnels": tunnel_limit(weakened),
            "transport_max_idle_conns": 32,
            "acl_file": format!("{INSIDE}/acl.yaml"),
        });
        let default = match &needs.sites {
            Sites::Open => json!({"name": "agent", "project": "run", "action": "open"}),
            Sites::Only(sites) => json!({
                "name": "agent", "project": "run", "action": "enforce", "allowed_domains": sites,
            }),
        };
        let acl = json!({"version": "v1", "services": [], "default": default});
        [("config.yaml", config), ("acl.yaml", acl)]
    }
}

impl ProxyAdapter for Smokescreen {
    fn name(&self) -> &'static str {
        NAME
    }

    fn version(&self) -> &'static str {
        VERSION
    }

    fn release(&self) -> ReleasePin {
        ReleasePin {
            url: "https://github.com/stripe/smokescreen/releases/download/v1.0.1/smokescreen_v1.0.1_linux_amd64.tar.gz",
            archive_sha256: "6021eda5f2c95e37c7fc1966debccf3714f8740e2784ed9e9d0087b21a0ccf06",
            program: ArchiveMember {
                path: "smokescreen_v1.0.1_linux_amd64/smokescreen",
                name: "smokescreen",
                sha256: "e232d546ff7ebdd1effdd084d0b7d92ebbedbdb872d59749f0cfd758749c904a",
            },
            licence: ArchiveMember {
                path: "smokescreen_v1.0.1_linux_amd64/LICENSE.txt",
                name: "LICENSE.txt",
                sha256: "87f4c6e8082dfe39d705be46f91dd329cfca135cbabff1ebdd278e934b9964ea",
            },
        }
    }

    fn containerfile(&self) -> String {
        "FROM scratch\nCOPY smokescreen /smokescreen\nCOPY LICENSE.txt /LICENSE.txt\nENTRYPOINT [\"/smokescreen\"]\n"
            .to_owned()
    }

    fn plan(&self, needs: &ProxyNeeds, weakened: Control) -> Result<ProxyPlan, ProxyError> {
        if let Some(entry) = needs.own.keys().next() {
            return Err(ProxyError::EntryNotUnderstood {
                proxy: NAME.to_owned(),
                entry: format!("container.proxies.{NAME}.{entry}"),
            });
        }
        let files = Smokescreen::documents(needs, weakened)
            .into_iter()
            .map(|(name, document)| PlanFile {
                name: name.to_owned(),
                text: document.to_string(),
            })
            .collect();
        let mut command = vec!["--config-file".to_owned(), format!("{INSIDE}/config.yaml")];
        #[cfg(feature = "test-support")]
        if weakened == Some(container_ports::Weakening::PrivateRangesAllowed) {
            command.push(ALLOW_PRIVATE.to_owned());
        }
        Ok(ProxyPlan {
            files,
            inside: INSIDE.to_owned(),
            command,
            // The last line that it says before it serves.
            ready: "CONNECT tunnel limiting enabled".to_owned(),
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
        weakened: Control,
        read_back: &[PlanFile],
    ) -> Result<(), ProxyError> {
        for (name, meant) in Smokescreen::documents(needs, weakened) {
            let read: Option<Value> = read_back
                .iter()
                .find(|f| f.name == name)
                .and_then(|f| serde_json::from_str(&f.text).ok());
            if read.as_ref() != Some(&meant) {
                return Err(ProxyError::FileDiffers {
                    proxy: NAME.to_owned(),
                    file: name.to_owned(),
                });
            }
        }
        Ok(())
    }

    fn connections(&self, log: &str) -> Vec<Connection> {
        let mut kept: Vec<Connection> = Vec::new();
        // Where each id is, so that a log of a hundred thousand lines is not searched a hundred thousand times each.
        let mut at: HashMap<String, usize> = HashMap::new();
        for line in log.lines() {
            let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            let Some(id) = value.get("id").and_then(Value::as_str) else {
                continue;
            };
            match value.get("msg").and_then(Value::as_str) {
                Some("CANONICAL-PROXY-DECISION") => {
                    let connection = decided(id, &value);
                    match at.get(id) {
                        Some(&index) => {
                            let known = &kept[index];
                            kept[index] = Connection {
                                end: known.end.clone(),
                                peer_address: known.peer_address.clone(),
                                bytes_in: known.bytes_in,
                                bytes_out: known.bytes_out,
                                ..connection
                            };
                        }
                        None => {
                            at.insert(id.to_owned(), kept.len());
                            kept.push(connection);
                        }
                    }
                }
                Some("CANONICAL-PROXY-CN-CLOSE") => {
                    let index = match at.get(id) {
                        Some(&index) => index,
                        None => {
                            at.insert(id.to_owned(), kept.len());
                            kept.push(decided(id, &value));
                            kept.len() - 1
                        }
                    };
                    closed(&mut kept[index], &value);
                }
                _ => {}
            }
        }
        kept
    }

    fn cannot(&self) -> Vec<&'static str> {
        vec!["record a plain request before it ends: until then the record does not show it"]
    }
}

/// What the proxy decided: the first thing that is known of a connection.
fn decided(id: &str, line: &Value) -> Connection {
    let text = |key: &str| {
        line.get(key)
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
    };
    let (server_address, server_port) = split_host(text("requested_host").unwrap_or_default());
    let allowed = line.get("allow").and_then(Value::as_bool).unwrap_or(false);
    let failed = text("error");
    let (outcome, error_type) = match (allowed, failed) {
        (false, _) => (
            Outcome::Refused,
            Some(refusal_type(text("decision_reason").unwrap_or_default())),
        ),
        (true, Some(error)) => (Outcome::Failed, Some(failure_type(error))),
        (true, None) => (Outcome::Allowed, None),
    };
    Connection {
        id: id.to_owned(),
        server_address: cut(server_address),
        server_port,
        peer_address: None,
        transport: "tcp",
        protocol: (text("proxy_type") != Some("connect")).then(|| "http".to_owned()),
        start: text("start_time").unwrap_or_default().to_owned(),
        end: None,
        outcome,
        error_type,
        bytes_in: None,
        bytes_out: None,
    }
}

/// What the proxy says when the connection ends: its end, its bytes, and the address that it really reached.
fn closed(connection: &mut Connection, line: &Value) {
    let text = |key: &str| {
        line.get(key)
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
    };
    connection.end = text("end_time").map(str::to_owned);
    connection.bytes_in = line.get("bytes_in").and_then(Value::as_u64);
    connection.bytes_out = line.get("bytes_out").and_then(Value::as_u64);
    connection.peer_address = text("outbound_remote_addr").map(|a| split_host(a).0);
    // A tunnel that ended badly was made all the same: it stays allowed, and says how it ended. Only a request that could not be made
    // is failed, and that is told by the decision.
    if let (Outcome::Allowed, Some(error)) = (connection.outcome, text("error")) {
        connection.error_type = Some(if error.contains("reset by peer") {
            "connection_reset".to_owned()
        } else {
            failure_type(error)
        });
    }
}

/// How long a name is kept: the longest that a name of the internet can be.
const LONGEST_NAME: usize = 253;

/// A name as long as it is, or cut where it passes what a name can be, with a mark that says so.
fn cut(name: String) -> String {
    if name.len() <= LONGEST_NAME {
        return name;
    }
    let end = name.floor_char_boundary(LONGEST_NAME);
    format!("{}[cut]", &name[..end])
}

/// `host:port`, `[v6]:port` or a bare host.
fn split_host(text: &str) -> (String, Option<u16>) {
    match text.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() || host.starts_with('[') => (
            host.trim_start_matches('[')
                .trim_end_matches(']')
                .to_owned(),
            port.parse().ok(),
        ),
        _ => (text.to_owned(), None),
    }
}

/// Why it was refused, as a short word: the rule that the proxy names, in lower case with underscores.
fn refusal_type(reason: &str) -> String {
    match reason
        .split("denied by rule 'Deny: ")
        .nth(1)
        .and_then(|r| r.split('\'').next())
    {
        Some(rule) => rule.trim().to_ascii_lowercase().replace([' ', '-'], "_"),
        None => "not_allowed".to_owned(),
    }
}

/// Why it failed, as a short word.
fn failure_type(error: &str) -> String {
    let error = error.to_ascii_lowercase();
    let word = if error.contains("no such host") {
        "dns"
    } else if error.contains("refused") {
        "connection_refused"
    } else if error.contains("timeout") || error.contains("deadline") {
        "timeout"
    } else {
        "other"
    };
    word.to_owned()
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
