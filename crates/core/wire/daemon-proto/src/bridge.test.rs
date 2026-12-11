use crate::{lift, v1, v2, Lifted, Lifts};

/// The second package's response wrapper carries the first package's resource in its one field and gives it back unchanged, including for a response of another name.
#[test]
fn a_resource_rides_in_its_responses_one_field_and_comes_back() {
    let daemon = v1::Daemon {
        name: "daemon".into(),
        pid: 7,
        ..Default::default()
    };
    let wire = v2::GetDaemonResponse::from_v1(daemon.clone()).unwrap();
    assert_eq!(wire.daemon.as_ref().map(|d| d.pid), Some(7));
    assert_eq!(wire.into_v1().unwrap(), daemon);
    // The same resource answers `StopDaemon` in a message of its own.
    let stopped = v2::StopDaemonResponse::from_v1(daemon.clone()).unwrap();
    assert_eq!(stopped.into_v1().unwrap(), daemon);
}

/// A response that arrives without its resource is the daemon's fault and the error names the response.
#[test]
fn a_response_without_its_resource_is_the_daemons_fault_named_by_the_response() {
    let refused = v2::GetBundleResponse::default().into_v1().unwrap_err();
    assert!(matches!(refused, Lifted::Unanswered("GetBundleResponse")));
    assert_eq!(
        refused.to_string(),
        "GetBundleResponse answered without its message"
    );
}

/// A search response carries the same pages of results a list response does and converts back unchanged.
#[test]
fn a_search_answers_the_pages_a_list_does() {
    let listed = v1::ListSessionsResponse {
        sessions: vec![v1::Session::default()],
        next_page_token: "t".into(),
    };
    let found = v2::SearchSessionsResponse::from_v1(listed.clone()).unwrap();
    assert_eq!(found.into_v1().unwrap(), listed);
}

/// An enum crosses between the two packages by its number.
#[test]
fn an_enum_crosses_by_its_number() {
    let live = v1::Session {
        state: v1::session::State::Live as i32,
        ..Default::default()
    };
    let lifted: v2::Session = lift(&live).unwrap();
    assert_eq!(lifted.state, v2::session::State::Live as i32);
    assert_eq!(
        v2::session::State::try_from(lifted.state)
            .unwrap()
            .as_str_name(),
        "STATE_LIVE"
    );
}

/// The bridge crosses bytes, so it holds only while the two packages' messages agree on number, name, type and label; the second package adds only response wrappers and drops only file formats.
#[test]
fn every_message_of_the_second_package_has_the_first_ones_fields() {
    // The bridge crosses bytes: it holds only where the two packages' messages
    // agree on number, name, type and label (their enums on their numbers).
    let set = crate::descriptors().expect("the descriptor set decodes");
    let messages = |package: &str| -> std::collections::BTreeMap<String, Vec<String>> {
        set.file
            .iter()
            .filter(|file| file.package() == package)
            .flat_map(|file| &file.message_type)
            .map(|message| {
                let fields = message
                    .field
                    .iter()
                    .map(|field| {
                        format!(
                            "{} {} {} {:?}",
                            field.number(),
                            field.name(),
                            field.type_name().rsplit('.').next().unwrap_or_default(),
                            field.label()
                        )
                    })
                    .collect();
                (message.name().to_string(), fields)
            })
            .collect()
    };
    let (first, second) = (messages("ctxloom.v1"), messages("ctxloom.v2"));
    let wrappers: Vec<&String> = second
        .keys()
        .filter(|name| !first.contains_key(*name))
        .collect();
    for (name, fields) in &second {
        if let Some(of_first) = first.get(name) {
            assert_eq!(fields, of_first, "{name} differs between the packages");
        }
    }
    // What the second has that the first lacks is a response wrapper, and
    // nothing else; what the first has that the second lacks is a file format.
    assert!(
        wrappers.iter().all(|name| name.ends_with("Response")),
        "{wrappers:?}"
    );
    let formats: Vec<&String> = first
        .keys()
        .filter(|name| !second.contains_key(*name))
        .collect();
    assert!(
        formats.iter().all(
            |name| name.starts_with("Held") || ["Discovery", "GiveUp"].contains(&name.as_str())
        ),
        "{formats:?}"
    );
}
