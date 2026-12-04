//! The stream a run's record is addressed to.

use super::cover;

// A run's stream is the one its id names: an id that is no UUID names none,
// and is refused rather than addressed as the nil UUID's stream, where the
// notices and the stop of every such run would meet.
#[test]
fn a_run_id_that_is_no_uuid_has_no_cover() {
    for run in ["not a uuid", "", "00000000-0000-0000-0000-000000000000"] {
        assert!(cover(run).is_err(), "{run:?}");
    }
    let run = "0195f0a4-7b1e-7000-8000-000000000001";
    let cover = cover(run).unwrap();
    assert_eq!(cover.domain, runs::RUN_DOMAIN);
    assert_eq!(
        cover.root.unwrap().value,
        uuid::Uuid::parse_str(run).unwrap().as_bytes().to_vec()
    );
}
