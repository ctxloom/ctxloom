//! What a person reads.

use super::size;

#[test]
fn sizes_are_said_as_a_person_reads_them() {
    assert_eq!(size(512), "512 B");
    assert_eq!(size(1_500), "1.5 kB");
    assert_eq!(size(1_200_000_000), "1.2 GB");
    assert_eq!(size(2_000_000_000_000_000), "2000.0 TB");
}
