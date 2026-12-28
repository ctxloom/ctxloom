//! The inbox is read from a projection that may be a moment behind the agent: the step that says that no ask waits and that the record
//! shows it declined waits for what is on its way, and does not read the list once (RUN-ASK-002 was red once for it: "1 asks of
//! brisk-copper-moth still wait", and green on the next run).

#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it writes a program of its own"
)]

mod common;

use std::os::unix::fs::PermissionsExt;

use common::passes;
use next_acceptance::world::World;

const SENTENCE: &str = r#"no ask of "brisk-copper-moth" waits, and its record shows this one as declined because nobody answered"#;

#[test]
fn a_list_that_is_behind_by_two_reads_is_waited_for() {
    let mut world = World::new();
    let counter = world.d.bin.join("reads");
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in\n\"inbox list --format json\") n=$(cat '{c}' 2>/dev/null || echo 0); echo $((n+1)) > '{c}'; if [ \"$n\" -lt 2 ]; then echo '[{{\"name\":\"a-b\",\"kind\":\"permission\",\"from\":\"brisk-copper-moth\",\"what\":\"x\"}}]'; else echo '[]'; fi;;\n\"inbox list --all --format json\") echo '[{{\"name\":\"a-b\",\"kind\":\"permission\",\"from\":\"brisk-copper-moth\",\"what\":\"x\",\"how\":\"declined\"}}]';;\n*) exit 0;;\nesac\n",
        c = counter.display()
    );
    let path = world.d.bin.join("ctxloom-next");
    std::fs::write(&path, script).expect("the fake program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("exec");
    world.d.set_program(path);
    passes(&mut world, SENTENCE);
}
