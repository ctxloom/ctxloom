use super::*;

fn ran(code: i32, stdout: &str, stderr: &str) -> Ran {
    Ran {
        line: "ctxloom-next x".into(),
        code: Some(code),
        stdout: stdout.into(),
        stderr: stderr.into(),
        ..Ran::default()
    }
}

#[test]
fn a_tagged_message_says_who_sent_it_and_whether_it_is_given_again() {
    let text = r#"<message id="m1" from="amber-quiet-heron" way="wake" again="true">check the tests</message>"#;
    let [message] = given(text).try_into().expect("one message");
    assert_eq!(message.id, "m1");
    assert_eq!(message.from.as_deref(), Some("amber-quiet-heron"));
    assert_eq!(message.way, "wake");
    assert!(message.again);
    assert_eq!(message.body, "check the tests");
}

#[test]
fn a_text_without_a_tag_is_one_message_with_no_sender() {
    let [message] = given("check the tests").try_into().expect("one message");
    assert_eq!(message.from, None);
    assert!(!message.again);
    assert_eq!(message.body, "check the tests");
}

#[test]
fn a_refusal_has_code_1_a_stable_code_and_the_names() {
    let right = ran(
        1,
        "",
        "brisk-copper-moth is in use since 17:02. (worker-in-use)\n",
    );
    assert!(refused(&right, &["brisk-copper-moth"]).is_ok());
    // Wrong: the code is that of a command written wrongly.
    assert!(refused(&ran(2, "", "x (worker-in-use)"), &[]).is_err());
    // Wrong: no stable code at the end.
    assert!(refused(&ran(1, "", "it is in use"), &[]).is_err());
    // Wrong: the worker is not named.
    assert!(refused(&right, &["calm-silver-newt"]).is_err());
}

#[test]
fn a_time_is_read_as_config_show_prints_it() {
    assert_eq!(short_time("10s"), Some(10));
    assert_eq!(short_time("5m"), Some(300));
    assert_eq!(short_time("24h"), Some(86_400));
    assert_eq!(short_time("soon"), None);
}

#[test]
fn a_time_that_is_set_is_not_ctxlooms_own_choice() {
    let shown = ran(
        0,
        "ask.wait   5m   default\nchild.longest-wait   1m   /home/alice/.ctxloom-next/config.json\n",
        "",
    );
    let ask = "the time that an ask waits for an answer";
    assert!(time_is_default(&shown, ask, 300).is_ok());
    assert!(time_is_default(&shown, ask, 600).is_err());
    let longest = "the longest wait before a new start";
    assert!(time_is_default(&shown, longest, 60).is_err());
}

#[test]
fn the_end_of_a_run_is_told_by_its_words() {
    assert_eq!(
        end_matches("stopped by you", "because it was stopped").ok(),
        Some(true)
    );
    assert_eq!(
        end_matches("exited (code 3)", "because its agent exited with code 3").ok(),
        Some(true)
    );
    assert_eq!(
        end_matches("exited (code 0)", "because its agent exited with code 3").ok(),
        Some(false)
    );
    assert_eq!(
        end_matches(
            "crashed: killed by signal 9",
            "as a failure, its agent killed by SIGKILL"
        )
        .ok(),
        Some(true)
    );
    assert_eq!(end_matches("working", "of a usage limit").ok(), Some(false));
    assert!(end_matches("usage limit", "because of the weather").is_err());
}

#[test]
fn a_time_on_the_clock_is_shown_in_hours_and_minutes() {
    // The clock of a test home starts at 2027-01-01 00:00 UTC.
    assert_eq!(clock_time(1_798_761_600), "00:00");
    assert_eq!(
        clock_time(1_798_761_600 + 18 * 3600 + 42 * 60 + 59),
        "18:42"
    );
}

#[test]
fn the_daemon_that_serves_is_named_by_its_process() {
    assert_eq!(
        serving_pid("daemon: serving (pid 4242) since 2027-01-01 00:00:00 UTC"),
        Some(4242)
    );
    assert_eq!(serving_pid("daemon: none runs"), None);
}

#[test]
fn a_time_in_json_is_rfc_3339_in_utc_and_is_read_back_to_its_second() {
    for seconds in [0, 86_399, 951_782_400, 1_798_000_000, 4_102_444_800] {
        assert_eq!(rfc3339_seconds(&rfc3339_text(seconds)), Some(seconds));
    }
    assert_eq!(rfc3339_text(1_798_000_000), "2026-12-23T04:26:40Z");
    assert_eq!(rfc3339_seconds("2026-12-23T04:26:40Z"), Some(1_798_000_000));
    // A second form is no time: the old seconds, a time of day, the offset form.
    assert_eq!(rfc3339_seconds("1798000000"), None);
    assert_eq!(rfc3339_seconds("04:26"), None);
    assert_eq!(rfc3339_seconds("2026-12-23T04:26:40+00:00"), None);
}

#[test]
fn a_worker_row_reads_its_times_from_the_one_form() {
    let row = row(&serde_json::json!({
        "name": "a", "state_kind": "usage-limit", "at": "1970-01-01T00:01:40Z", "until": "1970-01-01T00:03:20Z"
    }));
    assert_eq!((row.at, row.until), (Some(100), Some(200)));
}

/// A time with a part of a second is a time too: ctxloom's clock has fractions, and the text of a `Timestamp` then has them. Read to
/// its whole second, as the seconds that this driver was given before the one form of time were.
#[test]
fn a_time_with_a_part_of_a_second_is_read_to_its_second() {
    assert_eq!(
        rfc3339_seconds("2026-12-23T04:26:40.5Z"),
        Some(1_798_000_000)
    );
    assert_eq!(
        rfc3339_seconds("2026-12-23T04:26:40.123456789Z"),
        Some(1_798_000_000)
    );
    assert_eq!(rfc3339_seconds("2026-12-23T04:26:40.Z"), None);
    assert_eq!(rfc3339_seconds("2026-12-23T04:26:40.xZ"), None);
}
