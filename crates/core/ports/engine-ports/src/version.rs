//! A versionator stamp's VERSION, as semver orders it: the one "newer"
//! (s4-Q14, H-Q1) that the hook's hold ([`up_to_date`](crate::up_to_date)) and a
//! command's flush (`runs_application::command_flushes`) judge by, so no
//! fact is held by one side and refused by the other. Admission is not by
//! stamp: it is `daemon_api_contract::negotiate`'s, by the packages a call offers.

/// Whether stamp `own` names a newer VERSION than stamp `daemon`: semver
/// precedence of the `MAJOR.MINOR.PATCH[-pre]` each stamp
/// (`v<version>[-<hash>[-<YYYYMMDDTHHMMSS>]]`: a tagged release is the
/// version alone, an untagged clean build adds the hash, a dirty one the
/// build's time after it) carries. The hash and the time order nothing, so a
/// release and the builds of its version are neither newer; a stamp not of
/// the shape is never newer, nor older. The hash is told from a pre-release
/// by its shape (seven lowercase hex digits), so a tagged pre-release whose
/// last identifier is exactly that is read as a hash.
pub fn newer(own: &str, daemon: &str) -> bool {
    match (Version::of_stamp(own), Version::of_stamp(daemon)) {
        (Some(own), Some(daemon)) => own.precedes(&daemon) == std::cmp::Ordering::Greater,
        _ => false,
    }
}

/// `YYYYMMDDTHHMMSS`.
fn is_time(text: &str) -> bool {
    match text.split_once('T') {
        Some((date, time)) => {
            date.len() == 8
                && time.len() == 6
                && date.bytes().chain(time.bytes()).all(|b| b.is_ascii_digit())
        }
        None => false,
    }
}

/// versionator's short hash: seven lowercase hex digits.
fn is_hash(text: &str) -> bool {
    text.len() == 7 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A stamp's version, as semver orders it.
struct Version<'a> {
    numbers: [u64; 3],
    /// The pre-release identifiers; none, a release.
    pre: Vec<&'a str>,
}

impl<'a> Version<'a> {
    /// The version of `stamp`, or none when it is not a stamp's shape.
    fn of_stamp(stamp: &'a str) -> Option<Version<'a>> {
        let rest = stamp.strip_prefix('v')?;
        // The old dirty spelling, and a stamp cut short, are no stamp.
        if rest.ends_with('-') || rest.ends_with("-dirty") {
            return None;
        }
        // From the right: a build time, only after a hash, then a hash.
        let (rest, timed) = match rest.rsplit_once('-') {
            Some((rest, time)) if is_time(time) => (rest, true),
            _ => (rest, false),
        };
        let version = match rest.rsplit_once('-') {
            Some((version, hash)) if is_hash(hash) => version,
            _ if timed => return None,
            _ => rest,
        };
        let (core, pre) = match version.split_once('-') {
            Some((core, pre)) => (core, pre.split('.').collect()),
            None => (version, Vec::new()),
        };
        let parsed: Vec<u64> = core
            .split('.')
            .map(|n| {
                n.bytes()
                    .all(|b| b.is_ascii_digit())
                    .then(|| n.parse().ok())
                    .flatten()
            })
            .collect::<Option<_>>()?;
        let numbers: [u64; 3] = parsed.try_into().ok()?;
        if pre.iter().any(|id: &&str| id.is_empty()) {
            return None;
        }
        Some(Version { numbers, pre })
    }

    /// Semver precedence: the numbers; then a release above any of its
    /// pre-releases; then identifier by identifier, numbers by value and
    /// below words, a longer list above its prefix.
    fn precedes(&self, other: &Version<'_>) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        let by_numbers = self.numbers.cmp(&other.numbers);
        if by_numbers != Ordering::Equal {
            return by_numbers;
        }
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            (false, false) => {}
        }
        for (a, b) in self.pre.iter().zip(&other.pre) {
            let order = match (a.parse::<u64>(), b.parse::<u64>()) {
                (Ok(a), Ok(b)) => a.cmp(&b),
                (Ok(_), Err(_)) => Ordering::Less,
                (Err(_), Ok(_)) => Ordering::Greater,
                (Err(_), Err(_)) => a.cmp(b),
            };
            if order != Ordering::Equal {
                return order;
            }
        }
        self.pre.len().cmp(&other.pre.len())
    }
}

#[cfg(test)]
#[path = "version.test.rs"]
mod tests;
