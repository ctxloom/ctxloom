//! What the runtimes say, as ctxloom-next reads it. Docker names its fields with capitals and podman with lower case letters, and a
//! few of them are in other places: both are read here and nowhere else.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use container_ports::{ImageFacts, NetworkFacts};
use serde_json::Value;

/// The images of `text`, the answer of `image inspect`.
pub fn images(text: &str) -> Result<Vec<ImageFacts>, String> {
    let list: Vec<Value> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    list.iter().map(image).collect()
}

fn image(value: &Value) -> Result<ImageFacts, String> {
    let text = |key: &str| value.get(key).and_then(Value::as_str);
    let id = text("Id").ok_or("an image without an id")?;
    let id = if id.starts_with("sha256:") {
        id.to_owned()
    } else {
        format!("sha256:{id}")
    };
    let labels = value
        .pointer("/Config/Labels")
        .filter(|labels| labels.is_object())
        .or_else(|| value.get("Labels"))
        .map(labels_of)
        .unwrap_or_default();
    Ok(ImageFacts {
        id,
        size: value
            .get("Size")
            .and_then(Value::as_u64)
            .ok_or("an image whose size is no number")?,
        created: text("Created").unwrap_or_default().to_owned(),
        tags: value
            .get("RepoTags")
            .and_then(Value::as_array)
            .map(|tags| {
                tags.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        labels,
    })
}

fn labels_of(value: &Value) -> BTreeMap<String, String> {
    value
        .as_object()
        .map(|labels| {
            labels
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

/// The first network of `text`, the answer of `network inspect`.
pub fn network(text: &str) -> Result<NetworkFacts, String> {
    let list: Vec<Value> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let first = list.first().ok_or("no network")?;
    // Docker: IPAM.Config[0].{Subnet,Gateway}; podman: subnets[0].{subnet,gateway}.
    let range = first
        .pointer("/IPAM/Config/0")
        .or_else(|| first.pointer("/subnets/0"))
        .ok_or("a network without an address range")?;
    let field = |capital: &str, small: &str| {
        range
            .get(capital)
            .or_else(|| range.get(small))
            .and_then(Value::as_str)
    };
    let subnet = field("Subnet", "subnet").ok_or("a network without a subnet")?;
    let gateway = field("Gateway", "gateway")
        .and_then(|g| g.parse::<Ipv4Addr>().ok())
        .or_else(|| first_address(subnet));
    Ok(NetworkFacts {
        name: String::new(),
        kind: None,
        gateway,
        subnet: subnet.to_owned(),
    })
}

/// Every IPv4 range of every network in `text`, the answer of `network inspect` of several: what a new range must not overlap.
pub fn subnets(text: &str) -> Result<Vec<String>, String> {
    let list: Vec<Value> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for network in &list {
        // Docker: IPAM.Config[].Subnet; podman: subnets[].subnet.
        let docker = network.pointer("/IPAM/Config").and_then(Value::as_array);
        let podman = network.get("subnets").and_then(Value::as_array);
        for range in docker.into_iter().chain(podman).flatten() {
            let subnet = range
                .get("Subnet")
                .or_else(|| range.get("subnet"))
                .and_then(Value::as_str);
            if let Some(subnet) = subnet.filter(|s| !s.contains(':')) {
                found.push(subnet.to_owned());
            }
        }
    }
    Ok(found)
}

/// Whether a network is what it was asked to be, by what the runtime says of it: a network that was meant to lead nowhere is internal, and
/// a closed one with the wall's options has them in force (docker's gateway mode, podman's name service off). An older runtime may pass
/// over an option that it does not know without a word, and then the network is something else than it was asked for.
pub fn network_is(
    runtime: container_ports::Runtime,
    kind: container_ports::NetworkKind,
    text: &str,
) -> Result<(), String> {
    use container_ports::{NetworkKind, Runtime};
    let list: Vec<Value> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let first = list.first().ok_or("no network")?;
    let flag = |capital: &str, small: &str| {
        first
            .get(capital)
            .or_else(|| first.get(small))
            .and_then(Value::as_bool)
    };
    let internal = flag("Internal", "internal");
    let leads_out = kind == NetworkKind::Outward;
    if (internal == Some(true)) == leads_out || internal.is_none() {
        return Err(format!(
            "the network is {}internal, and {} was asked",
            if internal == Some(true) { "" } else { "not " },
            if leads_out {
                "one that leads out"
            } else {
                "one that leads nowhere"
            }
        ));
    }
    if kind != NetworkKind::Closed {
        return Ok(());
    }
    match runtime {
        Runtime::Docker => {
            let mode = first
                .pointer("/Options/com.docker.network.bridge.gateway_mode_ipv4")
                .and_then(Value::as_str);
            (mode == Some("isolated"))
                .then_some(())
                .ok_or_else(|| format!("the gateway mode is {mode:?}, and isolated was asked"))
        }
        Runtime::Podman => (flag("DNSEnabled", "dns_enabled") == Some(false))
            .then_some(())
            .ok_or_else(|| "the name service of the network is on, and off was asked".to_owned()),
    }
}

/// The names of the variables in what `inspect` said of a box's environment (`["A=1","B=2"]`).
pub fn env_names(text: &str) -> Result<Vec<String>, String> {
    let list: Option<Vec<String>> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    Ok(list
        .unwrap_or_default()
        .iter()
        .map(|entry| entry.split('=').next().unwrap_or_default().to_owned())
        .collect())
}

/// The variables that a runtime puts into a box by itself or an image says, and ctxloom allows. Any other, and any that names a proxy,
/// could send the box's traffic where ctxloom did not say, and the box is not started.
pub fn env_refused(names: &[String]) -> Vec<String> {
    const ALLOWED: [&str; 5] = ["PATH", "HOSTNAME", "HOME", "TERM", "container"];
    names
        .iter()
        .filter(|name| {
            name.to_ascii_lowercase().contains("proxy") || !ALLOWED.contains(&name.as_str())
        })
        .cloned()
        .collect()
}

/// The variables of an agent's box that ctxloom does not allow: the runtime's own five, the names ctxloom gave the box (a proxy's
/// address among them, which is ctxloom's own) and the names that the image sets and the caller allows. Any other is refused.
pub fn env_refused_for_agent(names: &[String], given: &[String]) -> Vec<String> {
    const OWN: [&str; 5] = ["PATH", "HOSTNAME", "HOME", "TERM", "container"];
    names
        .iter()
        .filter(|name| !OWN.contains(&name.as_str()) && !given.contains(name))
        .cloned()
        .collect()
}

/// The first address of an IPv4 range given as `a.b.c.d/n`: where a runtime has its own address in it.
fn first_address(subnet: &str) -> Option<Ipv4Addr> {
    let (base, bits) = subnet.split_once('/')?;
    let base: Ipv4Addr = base.parse().ok()?;
    let bits: u32 = bits.parse().ok().filter(|b| *b <= 30)?;
    let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);
    Some(Ipv4Addr::from((u32::from(base) & mask) + 1))
}

/// What `inspect` of a container or network says of it: its id, its name and its labels.
pub struct Thing {
    pub id: String,
    pub name: String,
    pub labels: BTreeMap<String, String>,
}

pub fn thing(line: &str) -> Result<Thing, String> {
    let value: Value = serde_json::from_str(line.trim()).map_err(|e| e.to_string())?;
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    Ok(Thing {
        id: text("id").ok_or("without an id")?,
        name: text("name")
            .map(|n| n.trim_start_matches('/').to_owned())
            .unwrap_or_default(),
        labels: value.get("labels").map(labels_of).unwrap_or_default(),
    })
}

#[cfg(test)]
#[path = "parse.test.rs"]
mod tests;
