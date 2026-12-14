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

/// The key of the fact that records a bootstrap digest: `station:{site}:bootstrap:{digest hex}`.
/// The digest is in it, so the relaunch of a station that died before attaching (another
/// bootstrap) is a key of its own and replaces the unspent one; the same digest again is a
/// DUPLICATE.
pub fn bootstrap_key(site: &str, digest: &[u8]) -> String {
    format!("station:{site}:bootstrap:{}", hex::encode(digest))
}

/// The key of the fact that records an attach key's digest: `station:{site}:attach:{digest hex}`,
/// so each attach's key is recorded once.
pub fn attach_key(site: &str, digest: &[u8]) -> String {
    format!("station:{site}:attach:{}", hex::encode(digest))
}

/// The site of the machine's ctxloom home: the UUIDv5 of `sites/host`, one id for every home.
/// Each data directory is its own store (K2), so two homes share the id without sharing a stream,
/// and the id does not move with the directory.
pub fn host_site() -> String {
    sessions::root_of("sites/host").to_string()
}

#[cfg(test)]
#[path = "name.test.rs"]
mod tests;
