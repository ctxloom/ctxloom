//! What a start in a container takes from what the companions answered.

use library::loadout::{ContainerDirectory, ContainerLoadout};

use super::*;
use crate::companions::{Asked, By, Registered};

#[test]
fn what_each_companion_asked_for_is_kept_with_who_registered_it_and_one_that_did_not_answer_asks_for_nothing(
) {
    let registered = vec![
        Registered {
            name: "acme".to_owned(),
            by: By::Project,
        },
        Registered {
            name: "silent".to_owned(),
            by: By::Person,
        },
    ];
    let asked = Asked {
        containers: vec![(
            "acme".to_owned(),
            ContainerLoadout {
                directories: vec![ContainerDirectory {
                    path: "/data/beta".to_owned(),
                    writable: true,
                }],
                variables: [("ACME_PROJECT".to_owned(), "beta".to_owned())].into(),
            },
        )],
        ..Asked::default()
    };
    let asks = asks_of(&registered, &asked);
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].name, "acme");
    assert_eq!(asks[0].by, By::Project);
    assert_eq!(asks[0].directories[0].path, "/data/beta");
    assert!(asks[0].directories[0].writable);
    assert_eq!(
        asks[0].variables,
        [("ACME_PROJECT".to_owned(), "beta".to_owned())]
    );
}
