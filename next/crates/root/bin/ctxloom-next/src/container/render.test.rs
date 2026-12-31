//! What a person reads.

use super::{kept_back_line, size};

#[test]
fn sizes_are_said_as_a_person_reads_them() {
    assert_eq!(size(512), "512 B");
    assert_eq!(size(1_500), "1.5 kB");
    assert_eq!(size(1_200_000_000), "1.2 GB");
    assert_eq!(size(2_000_000_000_000_000), "2000.0 TB");
}

#[test]
fn what_stays_for_want_of_its_record_says_what_a_person_can_do() {
    let said = kept_back_line(&["ctxloom-next-x-proxy (no space left)".to_owned()]).unwrap();
    assert!(
        said.contains("ctxloom-next-x-proxy (no space left)"),
        "{said}"
    );
    assert!(
        said.contains("again") && said.contains("by hand"),
        "the way to free it, and the way to give the record up: {said}"
    );
}

mod proxy {
    use container_app::BuiltProxy;
    use container_ports::Runtime;

    use super::super::{proxy_json, proxy_text};

    #[test]
    fn the_proxys_image_is_said_with_its_id() {
        let built = BuiltProxy {
            runtime: Runtime::Docker,
            proxy: "smokescreen".into(),
            version: "1.0.1".into(),
            tag: "ctxloom-next-proxy-smokescreen:1.0.1".into(),
            id: "sha256:abc".into(),
            size: 14_450_848,
            cleared: 0,
            left_alone: Vec::new(),
            kept_back: Vec::new(),
        };
        let lines = proxy_text(&built);
        assert_eq!(
            lines[0],
            "smokescreen 1.0.1: image made for docker (14.5 MB)"
        );
        assert_eq!(lines[1], "  image sha256:abc");
        assert_eq!(proxy_json(&built)["id"], "sha256:abc");
    }
}
