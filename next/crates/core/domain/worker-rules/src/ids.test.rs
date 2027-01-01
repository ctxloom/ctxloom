use super::*;

#[test]
fn a_run_is_named_by_its_worker_and_its_number() {
    assert_eq!(run_id("amber-quiet-heron", 2), "amber-quiet-heron.2");
}

#[test]
fn a_run_id_is_read_back_and_nothing_else_is() {
    assert_eq!(
        run_number("amber-quiet-heron", "amber-quiet-heron.2"),
        Some(2)
    );
    assert_eq!(
        run_number("amber-quiet-heron", "brisk-copper-moth.2"),
        None,
        "another worker's run"
    );
    assert_eq!(
        run_number("amber-quiet-heron", "amber-quiet-heron.0"),
        None,
        "runs count from 1"
    );
    assert_eq!(run_number("amber-quiet-heron", "amber-quiet-heron.x"), None);
    assert_eq!(run_number("amber-quiet-heron", "amber-quiet-heron"), None);
    assert_eq!(
        run_number("amber", "amber-quiet-heron.2"),
        None,
        "a name that is the start of another"
    );
}

#[test]
fn a_name_that_would_make_an_id_ambiguous_is_refused() {
    for good in ["amber-quiet-heron", "a", "worker-9"] {
        assert_eq!(check_name(good), Ok(()), "{good}");
    }
    for bad in [
        "",
        "amber.2",
        "amber quiet",
        "Amber",
        "-x",
        "x-",
        "a/b",
        "\u{e9}",
    ] {
        assert_eq!(check_name(bad), Err(BadName), "{bad:?}");
    }
}

#[test]
fn a_stream_root_is_one_function_of_the_name_and_of_the_run_id() {
    assert_eq!(
        worker_root("amber-quiet-heron"),
        worker_root("amber-quiet-heron")
    );
    assert_ne!(
        worker_root("amber-quiet-heron"),
        worker_root("brisk-copper-moth")
    );
    assert_ne!(
        run_root("amber-quiet-heron.1"),
        run_root("brisk-copper-moth.1")
    );
    assert_ne!(
        worker_root("amber-quiet-heron"),
        run_root("amber-quiet-heron"),
        "a worker and a run never share a root"
    );
}

#[test]
fn a_session_and_a_run_of_the_same_name_have_two_streams() {
    assert_ne!(
        session_root("brisk-copper-moth.2"),
        run_root("brisk-copper-moth.2")
    );
    assert_ne!(
        session_root("brisk-copper-moth"),
        worker_root("brisk-copper-moth")
    );
    assert_eq!(session_root("a.1"), session_root("a.1"));
}

#[test]
fn the_programs_id_of_a_message_is_a_uuid_that_depends_on_the_worker_and_the_message_alone() {
    let id = program_id("brave-otter", "m1");
    assert_eq!(id, program_id("brave-otter", "m1"));
    assert_ne!(id, program_id("brave-otter", "m2"));
    assert_ne!(id, program_id("calm-heron", "m1"));
    assert_eq!(id.len(), 36);
}
