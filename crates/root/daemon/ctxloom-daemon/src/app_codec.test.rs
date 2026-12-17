use super::*;

/// An empty payload under `type_url`: it names a type, which is all a lookup reads.
fn named(type_url: String) -> Any {
    Any {
        type_url,
        value: Default::default(),
    }
}

/// Every type URL one domain crate's own codec knows.
fn urls() -> Vec<(&'static str, Vec<String>)> {
    vec![
        ("sessions", sessions::codec().type_urls()),
        ("runs", runs::codec().type_urls()),
        ("projects", projects::codec().type_urls()),
        ("trust", trust::codec().type_urls()),
        ("station", station::codec().type_urls()),
        ("library-tree", library_tree::codec().type_urls()),
        ("user-settings", user_settings::codec().type_urls()),
        ("distill-runs", distill_runs::codec().type_urls()),
        ("tree-viewers", tree_viewers::codec().type_urls()),
        ("approvals", approvals::codec().type_urls()),
        ("scheduler", scheduler::codec().type_urls()),
    ]
}

/// Every message each registered domain declares is known to the application's codec: a payload
/// of one is not refused as of an unknown type, whichever domain's it is.
#[test]
fn test_app_codec_knows_every_domains_messages() {
    let codec = app_codec();
    for (domain, urls) in urls() {
        assert!(!urls.is_empty(), "{domain} declares messages");
        for url in urls {
            let known = !matches!(
                codec.decode(&named(url.clone())),
                Err(CodecError::UnknownType { .. })
            );
            assert!(known, "the app codec knows {url} of {domain}");
        }
    }
}

/// A type no domain declares is refused as unknown, naming its URL.
#[test]
fn test_app_codec_refuses_a_type_no_domain_declares() {
    let refused = app_codec().decode(&named("/not.a.Message".to_string()));
    assert!(
        matches!(&refused, Err(CodecError::UnknownType { type_url }) if type_url == "/not.a.Message"),
        "{refused:?}"
    );
}

/// A value of no type a domain declares is refused as unencodable.
#[test]
fn test_app_codec_refuses_to_encode_a_value_of_no_domain_type() {
    let refused = app_codec().encode(&Message::new("/not.a.Message".to_string(), 7_u32));
    assert!(
        matches!(refused, Err(CodecError::Unencodable { .. })),
        "{refused:?}"
    );
}
