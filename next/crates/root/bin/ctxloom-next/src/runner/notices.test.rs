//! What the parts of a runner see of the daemon's notices: each its own, none missed, none handed from one to another.

use super::*;

fn notice(told: &watch::Sender<Heard>, protocol: u32) {
    told.send_modify(|heard| {
        heard.count += 1;
        heard.protocol = protocol;
    });
}

/// Every part is told of a notice, and each is told once.
#[tokio::test]
async fn every_listener_is_told_of_a_notice_once() {
    let (notices, told) = Notices::fed();
    let mut parts = [notices.listener(), notices.listener(), notices.listener()];
    notice(&told, 1);
    for part in &mut parts {
        assert_eq!(
            part.next().await,
            Some(Heard {
                count: 1,
                protocol: 1
            })
        );
    }
    for part in &mut parts {
        let again = tokio::time::timeout(std::time::Duration::from_millis(50), part.next()).await;
        assert!(again.is_err(), "no notice came since");
    }
}

/// A part that begins after a notice came is told of it: separate subscriptions made one after another leave a gap in which a notice
/// is missed by the later ones, and this has none.
#[tokio::test]
async fn a_part_that_begins_after_a_notice_still_hears_it() {
    let (notices, told) = Notices::fed();
    let mut early = notices.listener();
    notice(&told, 2);
    let mut late = notices.listener();
    assert_eq!(early.next().await.map(|h| h.protocol), Some(2));
    assert_eq!(late.next().await.map(|h| h.protocol), Some(2));
}

/// A part that is busy while several come is told once, with what the last said: the part wants to know that the daemon serves, and
/// which protocol it speaks.
#[tokio::test]
async fn notices_that_came_while_a_part_was_busy_are_one_telling_with_the_last_protocol() {
    let (notices, told) = Notices::fed();
    let mut part = notices.listener();
    notice(&told, 1);
    notice(&told, 3);
    assert_eq!(
        part.next().await,
        Some(Heard {
            count: 2,
            protocol: 3
        })
    );
}

/// When nothing will come any more, a listener says so.
#[tokio::test]
async fn a_listener_of_a_notices_that_ended_says_so() {
    let (notices, told) = Notices::fed();
    let mut part = notices.listener();
    drop(told);
    assert_eq!(part.next().await, None);
}
