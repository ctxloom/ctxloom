//! The routes of the machine, as the kernel lists them (`/proc/net/route`): the ranges that a new network's must not overlap.

use std::net::Ipv4Addr;

/// The ranges (`a.b.c.d/n`) of the table `text`, but the default route's, which leads everywhere and so excludes nothing.
pub fn ranges(text: &str) -> Vec<String> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let mut columns = line.split_whitespace();
            let destination = u32::from_str_radix(columns.nth(1)?, 16).ok()?;
            let mask = u32::from_str_radix(columns.nth(5)?, 16).ok()?;
            // The kernel writes each as the number that its bytes in network order make in the machine's own byte order.
            let (destination, mask) = (destination.to_be(), mask.to_be());
            (mask != 0).then(|| format!("{}/{}", Ipv4Addr::from(destination), mask.count_ones()))
        })
        .collect()
}

#[cfg(test)]
#[path = "routes.test.rs"]
mod tests;
