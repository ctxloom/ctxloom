//! A station's stream: one per site, rooted on the UUIDv5 of
//! `stations/{site}`, as every ctxloom root is ([`sessions::root_of`]). The
//! site id is a plain id: a host's is derived from its data directory, a
//! container's minted by its launcher. No stream registers it.

/// The resource name of the site's attachment: `stations/{site}`.
pub fn station_name(site: &str) -> String {
    format!("stations/{site}")
}

/// The stream root of the site `site`: the UUIDv5 of its name.
pub fn station_root(site: &str) -> angzarr_embedded::v1::Uuid {
    angzarr_embedded::v1::Uuid::from_bytes(*sessions::root_of(&station_name(site)).as_bytes())
}

#[cfg(test)]
#[path = "name.test.rs"]
mod tests;
