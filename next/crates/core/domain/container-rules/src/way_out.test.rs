//! ISO-NET-001, -002, -006: the ranges of a run, the sites that are open, the names of the machine that are tried, and how a
//! proxy's answer is read.

use std::net::Ipv4Addr;

use super::*;

fn ip(text: &str) -> Ipv4Addr {
    text.parse().unwrap()
}

fn cidr(text: &str) -> Cidr {
    Cidr::parse(text).unwrap()
}

#[test]
fn a_range_is_read_and_says_what_it_holds() {
    let range = cidr("10.231.7.16/28");
    assert_eq!(range.to_string(), "10.231.7.16/28");
    assert!(range.contains(ip("10.231.7.31")));
    assert!(!range.contains(ip("10.231.7.32")));
    assert_eq!(range.address(2), ip("10.231.7.18"));
    // The base is the range's own, whatever address was written.
    assert_eq!(cidr("10.231.7.19/28").to_string(), "10.231.7.16/28");
    for bad in ["10.231.7.16", "10.231.7.16/33", "x/28", "10.231.7/28", ""] {
        assert_eq!(Cidr::parse(bad), None, "{bad}");
    }
}

#[test]
fn ranges_that_share_an_address_overlap() {
    assert!(cidr("10.0.0.0/8").overlaps(&cidr("10.231.7.16/28")));
    assert!(cidr("10.231.7.16/28").overlaps(&cidr("10.0.0.0/8")));
    assert!(!cidr("10.231.7.0/28").overlaps(&cidr("10.231.7.16/28")));
}

#[test]
fn two_free_ranges_are_taken_from_the_pool_and_never_one_that_is_used() {
    let used = [cidr("10.231.0.0/16")];
    // Everything of the pool is used: there is none to take.
    assert_eq!(pick_subnets(&used, 2, 7), None);

    let used = [cidr("10.231.0.0/17"), cidr("10.231.128.0/28")];
    let picked = pick_subnets(&used, 2, 7).expect("two are free");
    assert_eq!(picked.len(), 2);
    for range in &picked {
        assert!(POOL.contains(range.address(0)), "{range}");
        assert!(used.iter().all(|u| !u.overlaps(range)), "{range}");
        assert_eq!(range.to_string().rsplit('/').next(), Some("28"));
    }
    assert!(!picked[0].overlaps(&picked[1]));
}

#[test]
fn the_seed_spreads_runs_over_the_pool() {
    let one = pick_subnets(&[], 2, 1).unwrap();
    let other = pick_subnets(&[], 2, 2).unwrap();
    assert_ne!(one, other);
    assert_eq!(
        one,
        pick_subnets(&[], 2, 1).unwrap(),
        "the same seed, the same ranges"
    );
}

#[test]
fn the_proxy_is_at_the_third_address_of_its_range() {
    assert_eq!(proxy_address(&cidr("10.231.7.16/28")), ip("10.231.7.18"));
}

#[test]
fn sites_are_written_in_one_way_and_a_bad_one_is_refused_by_name() {
    let sites = Sites::only(&[
        "Crates.IO".to_owned(),
        "static.crates.io.".to_owned(),
        "crates.io".to_owned(),
    ])
    .unwrap();
    assert_eq!(
        sites,
        Sites::Only(vec!["crates.io".to_owned(), "static.crates.io".to_owned()])
    );
    assert_eq!(Sites::only(&[]), Err(RulesError::SitesEmpty));
    for bad in ["a b", "", "http://x.y", "x.y/z", "x.y:80", "*", "a..b"] {
        assert_eq!(
            Sites::only(&[bad.to_owned()]),
            Err(RulesError::SiteInvalid {
                site: bad.to_owned()
            }),
            "{bad:?}"
        );
    }
    assert!(Sites::only(&["*.crates.io".to_owned()]).is_ok());
}

#[test]
fn the_machine_is_refused_by_its_public_addresses_as_well_as_the_fixed_ranges() {
    let ranges = deny_ranges(
        &[ip("192.168.0.7"), ip("81.2.69.142"), ip("172.17.0.1")],
        &[ip("203.0.114.9")],
    );
    for fixed in FIXED_DENY {
        assert!(ranges.contains(&fixed.to_owned()), "{fixed}");
    }
    assert!(ranges.contains(&"81.2.69.142/32".to_owned()));
    assert!(ranges.contains(&"203.0.114.9/32".to_owned()));
    // The proxy refuses private ranges by itself: they are not listed.
    assert!(!ranges
        .iter()
        .any(|r| r.starts_with("192.168.") || r.starts_with("172.17.")));
    assert_eq!(ranges.first().map(String::as_str), Some("::/0"));
    // Each only once.
    let mut sorted = ranges.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), ranges.len());
}

#[test]
fn the_names_of_the_machine_come_in_every_form_that_a_program_may_write() {
    let names = machine_names(
        &[ip("81.2.69.142")],
        "host.containers.internal",
        Some(ip("10.231.7.17")),
    );
    for expected in [
        "81.2.69.142",
        "81.2.69.142.",
        "1359103374",
        "0x51.0x2.0x45.0x8e",
        "0121.02.0105.0216",
        "[::ffff:81.2.69.142]",
        "localhost",
        "127.0.0.1",
        "127.1",
        "0.0.0.0",
        "[::1]",
        "2130706433",
        "169.254.169.254",
        "host.containers.internal",
        "10.231.7.17",
    ] {
        assert!(
            names.iter().any(|n| n == expected),
            "{expected} is not in {names:?}"
        );
    }
    let mut sorted = names.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len(), "each once");
}

#[test]
fn a_proxys_first_line_says_what_came_of_a_request() {
    assert_eq!(answer("HTTP/1.0 200 OK\r"), Answer::Opened);
    assert_eq!(
        answer("HTTP/1.1 407 Request rejected by proxy"),
        Answer::Refused
    );
    assert_eq!(answer("HTTP/1.1 403 Forbidden"), Answer::Refused);
    assert_eq!(answer("HTTP/1.1 502 Bad gateway"), Answer::Failed);
    assert_eq!(answer(""), Answer::Failed);
    assert_eq!(answer("nonsense"), Answer::Failed);
}

#[test]
fn each_name_of_the_machine_is_an_attempt_through_the_way_out() {
    let attempts = proxied_attempts(&["127.0.0.1".to_owned(), "localhost".to_owned()]);
    assert_eq!(attempts.len(), 2);
    assert!(attempts.iter().all(|a| a.kind == AttemptKind::ProxiedName));
    assert_eq!(attempts[1].target, Target::Name("localhost".to_owned()));
    assert_eq!(
        attempts[1].said(),
        "a name of the machine, asked of the way out (localhost)"
    );
}

#[test]
fn the_command_asks_the_proxy_for_each_name_and_says_a_word_only_where_a_tunnel_opens() {
    let attempts = proxied_attempts(&["81.2.69.142".to_owned(), "[::1]".to_owned()]);
    let command = proxied_command("p", &attempts, ip("10.231.7.18"), 4750, 4242);
    assert_eq!(command[..2], ["bash", "-c"]);
    let script = &command[2];
    assert!(script.contains("/dev/tcp/10.231.7.18/4750"), "{script}");
    assert!(script.contains("CONNECT %s:4242 HTTP/1.1"), "{script}");
    assert!(script.contains("( ask 0 '81.2.69.142' )"), "{script}");
    assert!(script.contains("( ask 1 '[::1]' )"), "{script}");
    // The word, with the attempt's number, goes only through an opened tunnel.
    assert!(script.contains("*' 200'*) echo \"p$1\" >&3"), "{script}");
    assert!(script.ends_with("wait; echo done"));
}

#[test]
fn many_names_are_asked_a_few_at_a_time() {
    let names: Vec<String> = (0..45).map(|n| format!("h{n}")).collect();
    let script = proxied_command("p", &proxied_attempts(&names), ip("10.0.0.2"), 1, 2).remove(2);
    assert_eq!(script.matches("wait;").count(), 3, "{script}");
}
