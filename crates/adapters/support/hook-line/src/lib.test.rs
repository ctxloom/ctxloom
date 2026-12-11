//! The line against a counting dialer: no network, a lazy channel to nowhere.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use super::*;

const WITHIN: Duration = Duration::from_secs(1);

fn cert(tag: u8) -> PublicCert {
    PublicCert::from_der(vec![0x30, tag]).unwrap()
}

/// A line whose dialer counts its dials, and fails the first `failing` of
/// them.
fn counting(failing: usize) -> (HookLine, Arc<AtomicUsize>) {
    let dials = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&dials);
    let line = HookLine::dialing(Box::new(move |_, _, _| {
        let nth = counted.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            match nth < failing {
                true => Err("refused".to_string()),
                false => Ok(Channel::from_static("http://127.0.0.1:1").connect_lazy()),
            }
        })
    }));
    (line, dials)
}

/// Asking for the same endpoint and certificate again dials once: the
/// second ask is answered by the first's channel.
#[test]
fn the_same_endpoint_and_certificate_dial_once() {
    let (line, dials) = counting(0);
    line.block_on(async {
        line.channel("https://127.0.0.1:1", &cert(1), WITHIN)
            .await
            .unwrap();
        line.channel("https://127.0.0.1:1", &cert(1), WITHIN)
            .await
            .unwrap();
        line.channel("https://127.0.0.1:1", &cert(1), WITHIN)
            .await
            .unwrap();
    });
    assert_eq!(dials.load(Ordering::SeqCst), 1);
}

/// A different certificate, or a different endpoint, is a different
/// channel: a daemon restarted with a new certificate is never handed the
/// old channel.
#[test]
fn another_certificate_or_endpoint_dials_again() {
    let (line, dials) = counting(0);
    line.block_on(async {
        line.channel("https://127.0.0.1:1", &cert(1), WITHIN)
            .await
            .unwrap();
        line.channel("https://127.0.0.1:1", &cert(2), WITHIN)
            .await
            .unwrap();
        line.channel("https://127.0.0.1:2", &cert(1), WITHIN)
            .await
            .unwrap();
    });
    assert_eq!(dials.load(Ordering::SeqCst), 3);
}

/// A dial that fails is reported and not kept: the next ask dials again,
/// so a daemon that was not yet up is reached once it is.
#[test]
fn a_failed_dial_is_not_kept() {
    let (line, dials) = counting(1);
    line.block_on(async {
        let first = line.channel("https://127.0.0.1:1", &cert(1), WITHIN).await;
        assert_eq!(first.err().as_deref(), Some("refused"));
        line.channel("https://127.0.0.1:1", &cert(1), WITHIN)
            .await
            .unwrap();
        line.channel("https://127.0.0.1:1", &cert(1), WITHIN)
            .await
            .unwrap();
    });
    assert_eq!(dials.load(Ordering::SeqCst), 2);
}

/// Callers racing for the first channel dial once between them.
#[test]
fn concurrent_first_asks_dial_once() {
    let (line, dials) = counting(0);
    let line = Arc::new(line);
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let line = Arc::clone(&line);
            std::thread::spawn(move || {
                line.block_on(line.channel("https://127.0.0.1:1", &cert(1), WITHIN))
                    .unwrap();
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    assert_eq!(dials.load(Ordering::SeqCst), 1);
}

/// The line keeps its newest [`KEPT`] channels: one past that drops the
/// oldest, which then dials again.
#[test]
fn the_oldest_channel_is_dropped_past_the_cap() {
    let (line, dials) = counting(0);
    line.block_on(async {
        for tag in 0..=KEPT as u8 {
            line.channel("https://127.0.0.1:1", &cert(tag), WITHIN)
                .await
                .unwrap();
        }
        line.channel("https://127.0.0.1:1", &cert(0), WITHIN)
            .await
            .unwrap();
    });
    assert_eq!(dials.load(Ordering::SeqCst), KEPT + 2);
}
