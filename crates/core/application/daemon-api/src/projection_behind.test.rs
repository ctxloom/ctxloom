use super::*;

fn behind() -> ProjectionBehind {
    ProjectionBehind {
        projector: "session-index".to_string(),
        domain: "sessions".to_string(),
        root: "0123456789abcdef0123456789abcdef".to_string(),
        from: 3,
        to: 7,
    }
}

/// The notice a projector behind carries is this crate's code, the stream and
/// range as args, and its en-US text naming the projector.
#[test]
fn the_notice_names_the_projector_the_stream_and_the_range() {
    let notice = behind().notice();
    assert_eq!(notice.code, "daemon-api-projection-behind");
    let arg = |name: &str| {
        notice
            .args
            .iter()
            .find(|arg| arg.name == name)
            .map(|arg| arg.value.as_str())
    };
    assert_eq!(arg("projector"), Some("session-index"));
    assert_eq!(arg("domain"), Some("sessions"));
    assert_eq!(arg("root"), Some("0123456789abcdef0123456789abcdef"));
    assert_eq!(arg("from"), Some("3"));
    assert_eq!(arg("to"), Some("7"));
    assert_eq!(notice.text, behind().to_string());
    assert!(notice.text.contains("session-index"), "{}", notice.text);
}

/// The notice is built from the `Behind` a held projection reports, carrying the projector, stream and range unchanged.
#[test]
fn it_is_made_from_what_a_held_projection_says() {
    let from = Behind {
        projector: "session-index",
        domain: "sessions".to_string(),
        root: "0123456789abcdef0123456789abcdef".to_string(),
        from: 3,
        to: 7,
        as_of: None,
    };
    assert_eq!(ProjectionBehind::from(from), behind());
}
