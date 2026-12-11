use super::*;
use angzarr_embedded::Timestamp;

fn behind(projector: &'static str, as_of: Option<i64>) -> Behind {
    Behind {
        projector,
        domain: "sessions".to_string(),
        root: "00".to_string(),
        from: 1,
        to: 3,
        as_of: as_of.map(|seconds| Timestamp { seconds, nanos: 0 }),
    }
}

/// Nothing behind, nothing said: a normal answer stays quiet.
#[test]
fn a_read_of_projections_that_are_not_behind_says_nothing() {
    assert!(AsOf::of_reads(&["session-index"], &[]).is_empty());
    assert!(AsOf::of_reads(&["session-index"], &[behind("board", Some(5))]).is_empty());
}

/// A read of a projection that is behind says the newest instant folded on the
/// streams it is behind on, as a notice naming the projector and the time.
#[test]
fn a_read_of_a_projection_behind_says_the_newest_instant_it_folded() {
    let notices = AsOf::of_reads(
        &["session-index", "pending-messages"],
        &[
            behind("session-index", Some(100)),
            behind("session-index", Some(300)),
            behind("session-index", Some(200)),
        ],
    );
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0].code, "daemon-api-as-of");
    let arg = |name: &str| {
        notices[0]
            .args
            .iter()
            .find(|arg| arg.name == name)
            .map(|arg| arg.value.as_str())
    };
    assert_eq!(arg("projector"), Some("session-index"));
    assert_eq!(arg("time"), Some("1970-01-01T00:05:00Z"));
    assert!(
        notices[0].text.contains("1970-01-01T00:05:00Z"),
        "{}",
        notices[0].text
    );
}

/// A projection behind that folded nothing of the stream has no instant to say.
#[test]
fn a_projection_behind_with_no_instant_says_nothing() {
    assert!(AsOf::of_reads(&["session-index"], &[behind("session-index", None)]).is_empty());
}
