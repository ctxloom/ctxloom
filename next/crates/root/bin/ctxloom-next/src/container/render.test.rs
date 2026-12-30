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

mod way {
    use container_app::{
        Attempt, BuiltProxy, CheckReport, RuntimeCheck, Tried, Verdict, WayFailure, WayTried,
    };
    use container_ports::{ProxyError, Runtime};

    use super::super::{check_json, check_text, proxy_json, proxy_text};

    fn report(way: WayTried) -> CheckReport {
        CheckReport {
            runtimes: vec![RuntimeCheck {
                runtime: Runtime::Podman,
                tried: Tried::Verdict {
                    verdict: Verdict::Holds {
                        refused: 14,
                        unjudged: vec![],
                    },
                    attempts: 14,
                },
                way: Some(way),
            }],
            cleared: 0,
            left_alone: Vec::new(),
            kept_back: Vec::new(),
        }
    }

    fn holds(refused: usize) -> WayTried {
        WayTried::Verdict {
            proxy: "smokescreen".into(),
            version: "1.0.1".into(),
            verdict: Verdict::Holds {
                refused,
                unjudged: vec![],
            },
            names: refused,
        }
    }

    #[test]
    fn the_check_says_the_way_out_under_the_wall_in_the_plans_words() {
        let lines = check_text(&report(holds(23)));
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].starts_with("podman   holds the wall"), "{lines:?}");
        assert_eq!(
            lines[1],
            "         way out: smokescreen 1.0.1, 23 names of this machine refused"
        );
    }

    #[test]
    fn a_yes_for_one_runtime_says_which_were_not_tried_and_how_to_ask_for_one_alone() {
        let mut both = report(holds(23));
        both.runtimes.push(RuntimeCheck {
            runtime: Runtime::Docker,
            tried: Tried::NoImage,
            way: None,
        });
        assert!(both.holds());
        let lines = check_text(&both);
        let last = lines.last().unwrap();
        assert!(
            last.contains("docker")
                && last.contains("Not tried")
                && last.contains("--runtime docker"),
            "{lines:?}"
        );
        assert_eq!(
            check_json(&both)["not_tried"],
            serde_json::json!(["docker"])
        );
        // Nothing is said of it where every runtime was tried.
        assert_eq!(check_text(&report(holds(23))).len(), 2);
        assert_eq!(
            check_json(&report(holds(23)))["not_tried"],
            serde_json::json!([])
        );
    }

    #[test]
    fn a_way_that_could_not_be_tried_says_why_and_what_to_run() {
        let lines = check_text(&report(WayTried::NotTried(ProxyError::ProgramMissing {
            proxy: "smokescreen".into(),
            command: "ctxloom-next container build --proxy".into(),
        })));
        assert!(lines[1].contains("way out: not tried"), "{lines:?}");
        assert!(
            lines[1].contains("ctxloom-next container build --proxy"),
            "{lines:?}"
        );
        let json = check_json(&report(WayTried::Failed(WayFailure::Proxy(
            ProxyError::Cannot {
                proxy: "smokescreen".into(),
                what: "x".into(),
            },
        ))));
        assert_eq!(json["runtimes"][0]["way_out"]["result"], "failed");
    }

    #[test]
    fn a_hole_and_a_check_that_proves_nothing_are_not_said_as_a_hold() {
        let dont = WayTried::Verdict {
            proxy: "smokescreen".into(),
            version: "1.0.1".into(),
            verdict: Verdict::DoesNotHold {
                reached: Vec::<Attempt>::new(),
            },
            names: 23,
        };
        assert!(check_text(&report(dont))[1].contains("way out does not hold"));
        let nothing = WayTried::Verdict {
            proxy: "smokescreen".into(),
            version: "1.0.1".into(),
            verdict: Verdict::ProvesNothing { unjudged: vec![] },
            names: 23,
        };
        assert!(check_text(&report(nothing))[1].contains("proves nothing"));
        assert_eq!(
            check_json(&report(holds(23)))["runtimes"][0]["way_out"]["refused"],
            23
        );
    }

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
