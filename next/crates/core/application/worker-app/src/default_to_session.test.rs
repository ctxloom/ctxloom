use super::*;

fn aside(session: u32, still_waits: bool) -> StoreSetAside {
    StoreSetAside {
        r#where: "/aside".into(),
        session,
        name: "brisk-copper-moth".into(),
        orchestrator: "amber-quiet-heron".into(),
        still_waits,
        run: "brisk-copper-moth.2.1".into(),
    }
}

/// The session is told always when there is one, with the run whose store it was and whether the worker rests all the same: what follows
/// is the session's to decide by its own record.
#[test]
fn a_store_set_aside_is_told_to_the_session_with_its_run_also_when_the_worker_rests() {
    for still_waits in [false, true] {
        let fact = store_aside(&aside(2, still_waits)).expect("told");
        assert_eq!(fact.run, "brisk-copper-moth.2.1");
        assert_eq!(fact.still_waits, still_waits);
    }
    assert!(
        store_aside(&aside(0, false)).is_none(),
        "no session, nobody to tell"
    );
}
