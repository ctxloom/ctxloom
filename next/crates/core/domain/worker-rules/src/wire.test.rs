use words_v2::wire::Urgency as Word;

use super::*;

/// The numbers here are the proto's: a change of either side fails here.
#[test]
fn ways_have_the_numbers_of_the_proto() {
    let table = [
        (Way::Wake, Word::Wake),
        (Way::Steer, Word::Steer),
        (Way::Urgent, Word::Urgent),
        (Way::Interrupt, Word::Interrupt),
    ];
    for (way, word) in table {
        assert_eq!(way.to_wire(), word as i32, "{way:?}");
        assert_eq!(Way::from_wire(word as i32), way, "{word:?}");
    }
}

/// An unspecified or unknown number is a wake and never a failure.
#[test]
fn a_number_that_names_no_way_is_a_wake() {
    for n in [0, 5, -1, i32::MAX] {
        assert_eq!(Way::from_wire(n), Way::Wake, "{n}");
    }
}
