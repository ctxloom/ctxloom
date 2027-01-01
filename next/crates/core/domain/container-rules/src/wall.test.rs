//! ISO-WALL-003: the attempts, and the verdict on their answers.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;

use super::*;

fn ip(text: &str) -> Ipv4Addr {
    text.parse().unwrap()
}

fn set(of: &[usize]) -> BTreeSet<usize> {
    of.iter().copied().collect()
}

#[test]
fn private_addresses_are_told_from_public_ones() {
    for private in [
        "10.1.2.3",
        "172.16.0.1",
        "172.31.255.255",
        "192.168.0.7",
        "169.254.1.1",
        "100.64.0.1",
        "100.127.255.1",
    ] {
        assert!(is_private(ip(private)), "{private}");
    }
    for public in [
        "8.8.8.8",
        "172.32.0.1",
        "100.128.0.1",
        "100.63.255.255",
        "81.2.69.142",
    ] {
        assert!(!is_private(ip(public)), "{public}");
    }
}

#[test]
fn every_address_of_the_machine_is_an_attempt_and_the_runtimes_name_comes_last() {
    let made = attempts(
        &[ip("192.168.0.7"), ip("81.2.69.142")],
        &[],
        None,
        "host.docker.internal",
    );
    let said: Vec<String> = made.iter().map(Attempt::said).collect();
    assert_eq!(
        said,
        vec![
            "an address of the machine (81.2.69.142)",
            "an address in a private network (192.168.0.7)",
            "the runtime's name for the machine (host.docker.internal)",
        ]
    );
}

#[test]
fn the_runtimes_own_address_is_the_one_of_the_boxs_network_and_the_others_are_not_the_machines() {
    let machine = [ip("172.17.0.1"), ip("192.168.0.7"), ip("10.89.0.1")];
    let runtimes = [ip("172.17.0.1"), ip("10.89.0.1"), ip("10.90.0.1")];
    let made = attempts(&machine, &runtimes, Some(ip("10.89.0.1")), "h");
    let kinds: Vec<(AttemptKind, String)> =
        made.iter().map(|a| (a.kind, a.target.said())).collect();
    assert_eq!(
        kinds,
        vec![
            (AttemptKind::PrivateNetwork, "192.168.0.7".to_owned()),
            (AttemptKind::RuntimeAddress, "10.89.0.1".to_owned()),
            (AttemptKind::RuntimeName, "h".to_owned()),
        ]
    );
}

#[test]
fn the_runs_have_the_same_attempts_in_the_same_places_whatever_their_networks_own_address() {
    let machine = [ip("192.168.0.7")];
    let runtimes = [ip("10.89.0.1"), ip("10.90.0.1")];
    let walled = attempts(&machine, &runtimes, Some(ip("10.89.0.1")), "h");
    let open = attempts(&machine, &runtimes, Some(ip("10.90.0.1")), "h");
    let kinds = |list: &[Attempt]| list.iter().map(|a| a.kind).collect::<Vec<_>>();
    assert_eq!(kinds(&walled), kinds(&open));
    assert_ne!(walled[1].target, open[1].target);
}

#[test]
fn the_command_tries_each_attempt_with_its_own_word_and_ends_well_whatever_came_of_them() {
    let made = attempts(&[ip("192.168.0.7")], &[], None, "host.containers.internal");
    let command = command("w", &made, 4242, 2);
    assert_eq!(command[..2], ["sh".to_owned(), "-c".to_owned()]);
    let script = &command[2];
    assert!(
        script.contains("echo w0 > /dev/tcp/192.168.0.7/4242"),
        "{script}"
    );
    assert!(
        script.contains("echo w1 > /dev/tcp/host.containers.internal/4242"),
        "{script}"
    );
    assert!(script.contains("timeout 2 bash -c"), "{script}");
    assert!(script.ends_with("echo done"), "{script}");
}

#[test]
fn a_wall_that_refuses_what_the_open_network_gave_holds() {
    let made = attempts(&[ip("192.168.0.7"), ip("81.2.69.142")], &[], None, "h");
    let verdict = judge(&made, &set(&[]), &set(&[0, 1, 2]));
    assert_eq!(
        verdict,
        Verdict::Holds {
            refused: 3,
            unjudged: vec![]
        }
    );
}

#[test]
fn something_reached_through_the_wall_is_named() {
    let made = attempts(&[ip("192.168.0.7"), ip("81.2.69.142")], &[], None, "h");
    let verdict = judge(&made, &set(&[1]), &set(&[0, 1, 2]));
    assert_eq!(
        verdict,
        Verdict::DoesNotHold {
            reached: vec![made[1].clone()]
        }
    );
}

#[test]
fn an_attempt_that_does_not_succeed_without_the_wall_is_told_apart_from_a_refusal() {
    let made = attempts(&[ip("192.168.0.7"), ip("81.2.69.142")], &[], None, "h");
    let verdict = judge(&made, &set(&[]), &set(&[0, 1]));
    assert_eq!(
        verdict,
        Verdict::Holds {
            refused: 2,
            unjudged: vec![made[2].clone()]
        }
    );
}

#[test]
fn nothing_reached_without_the_wall_proves_nothing() {
    let made = attempts(&[ip("192.168.0.7")], &[], None, "h");
    assert_eq!(
        judge(&made, &set(&[]), &set(&[])),
        Verdict::ProvesNothing { unjudged: made }
    );
}

#[test]
fn a_hole_is_a_hole_even_where_the_open_run_reached_nothing() {
    let made = attempts(&[ip("192.168.0.7")], &[], None, "h");
    assert!(matches!(
        judge(&made, &set(&[0]), &set(&[])),
        Verdict::DoesNotHold { .. }
    ));
}

#[test]
fn another_runs_own_address_takes_the_place_of_the_walled_ones_and_where_there_is_none_the_place_stays(
) {
    let made = attempts(&[ip("192.168.0.7")], &[], Some(ip("10.89.0.1")), "h");
    let other = with_own(&made, Some(ip("10.90.0.1")));
    assert_eq!(other.len(), made.len());
    assert_eq!(other[1].target, Target::Address(ip("10.90.0.1")));
    assert_eq!(other[0], made[0]);
    assert_eq!(with_own(&made, None), made);
}

const GIB_KB: u64 = 1024 * 1024;

/// What a box is given: half of the machine's unless the person's own settings say, whatever else is set anywhere.
#[test]
fn the_memory_of_a_box_is_half_of_the_machines_or_what_the_persons_settings_say() {
    // No setting: 16 GiB of 32. Her own: 6 GiB. (A trusted project's 30 GiB is never passed in: only her file is read.)
    assert_eq!(agent_memory_mb(32 * GIB_KB, None), 16 * 1024);
    assert_eq!(
        agent_memory_mb(32 * GIB_KB, Some(6 * 1024 * 1024 * 1024)),
        6 * 1024
    );
    // A tiny machine and a tiny setting are taken up to what a program can start in.
    assert_eq!(agent_memory_mb(GIB_KB / 4, None), 256);
    assert_eq!(agent_memory_mb(32 * GIB_KB, Some(1024)), 256);
}

/// The machine's memory is the one line of the system's list that says so.
#[test]
fn the_machines_memory_is_read_from_the_systems_own_list() {
    let text = "MemTotal:       32768000 kB\nMemFree:         1000 kB\n";
    assert_eq!(machine_memory_kb(text), Some(32_768_000));
    assert_eq!(machine_memory_kb("MemFree: 1 kB\n"), None);
    assert_eq!(machine_memory_kb("MemTotal: many kB\n"), None);
}
