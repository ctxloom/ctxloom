#!/usr/bin/env bash
# Self-test of containment-check.sh against fixture trees (design r11 section 7,
# rules G1-G6, G9 and G10): one violating fixture per rule fails under its own rule
# id; a clean tree (a tokio `Runtime`, `Runtime::word()`, a comment, test code)
# passes; an allowance covers only its own paths and rules; a stale allowance,
# one naming a path that does not exist, one with no why, and one covering a
# strict-zone (G6) production file each fail. The real tree is judged by
# `just lint-containment`, not here.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
check="$here/containment-check.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fixture() { # source, [allow], [path under the fixture]
  local d rel=${3:-crates/core/application/x/src/lib.rs}
  d=$(mktemp -d "$work/f.XXXXXX")
  mkdir -p "$d/$(dirname "$rel")" "$d/scripts"
  printf '%s\n' "$1" > "$d/$rel"
  [ -n "${2:-}" ] && printf '%s\n' "$2" > "$d/scripts/containment-allow.txt"
  echo "$d"
}
expect() { # code, dir, label, [rule id the failure must name]
  local got=0 out
  out=$("$check" "$2" 2>&1) || got=$?
  if [ "$got" != "$1" ]; then
    echo "selftest FAIL: $3 (exit $got, wanted $1)" >&2
    echo "$out" >&2
    exit 1
  fi
  if [ -n "${4:-}" ] && [[ $out != *": $4"* ]]; then
    echo "selftest FAIL: $3 (the failure does not name $4)" >&2
    echo "$out" >&2
    exit 1
  fi
}

runtime=crates/adapters/driven/container-runtime/src/lib.rs
cli=crates/adapters/driving/container-cli/src/lib.rs
crate_allow='crates/adapters/driven/container-runtime/* | * | the engine adapter'

# the_clean_fixture_passes
expect 0 "$(fixture 'fn f() { let rt = tokio::runtime::Runtime::new(); let _ = Runtime::word(); }')" the_clean_fixture_passes
expect 0 "$(fixture '// runs under podman or docker
/// a docker note
fn f() {}')" "a comment is no literal"
expect 0 "$(fixture '#[cfg(test)]
mod tests { const E: &str = "podman"; }')" "a cfg(test) module"
expect 0 "$(fixture '#[cfg(any(test, feature = "test-support"))]
#[must_use]
fn sample() -> &'"'"'static str { "container-rootless" }')" "a cfg(any(test, ..)) item under another attribute"
expect 1 "$(fixture '#[cfg(not(test))]
const E: &str = "podman";')" "cfg(not(test)) is production" G2

# G1: dependency
cargo() { # package name, dependency line, [table]
  printf '[package]\nname = "%s"\n\n[%s]\n%s\n' "$1" "${3:-dependencies}" "$2"
}
expect 1 "$(fixture "$(cargo container-cli 'container-runtime.workspace = true')" '' crates/adapters/driving/container-cli/Cargo.toml)" "G1: a crate other than ctxloom-compose lists container-runtime" G1
expect 1 "$(fixture "$(cargo isolation-application 'container-runtime = { path = "../x" }' dev-dependencies)" '' crates/core/application/isolation-application/Cargo.toml)" "G1: a dev-dependency counts" G1
expect 1 "$(fixture "$(cargo container-runtime 'run-launcher.workspace = true')" '' crates/adapters/driven/container-runtime/Cargo.toml)" "G1: container-runtime lists run-launcher" G1
expect 0 "$(fixture "$(cargo ctxloom-compose 'container-runtime.workspace = true')" '' crates/root/compose/ctxloom-compose/Cargo.toml)" "G1: ctxloom-compose may list container-runtime"

# G2: engine names, in Rust and in user-facing text
expect 1 "$(fixture 'const E: &str = "podman";')" "G2: an engine name in a string literal" G2
expect 1 "$(fixture 'fn docker_host() {}')" "G2: an engine name in an identifier" G2
expect 1 "$(fixture 'struct WslDistro;')" "G2: an engine name in a type" G2
expect 1 "$(fixture 'x-fix = install docker or podman' '' crates/core/domain/x/locales/en-US/messages.ftl)" "G2: an engine name in a Fluent message" G2
expect 1 "$(fixture 'Run it under Podman.' '' docs/guide.md)" "G2: an engine name in the docs" G2
expect 1 "$(fixture 'Run it under Podman.' '' README.md)" "G2: an engine name in the README" G2
expect 0 "$(fixture 'Run it under Podman.' '' docs/reviews/2026-01-01-note.md)" "G2: a dated review record is not user text"
expect 0 "$(fixture 'Run it under Podman.' '' docs/plans/x.md)" "G2: a plan record is not user text"
expect 0 "$(fixture 'Run it under Podman.' '' docs/decisions/x.md)" "G2: a decision record is not user text"
expect 0 "$(fixture 'Bring a Dockerfile.' '' crates/core/read-model/library/resources/builtin/x/prompts/p.md)" "G2: an agent prompt is not user text"
expect 0 "$(fixture 'Run it under Podman.' '' CLAUDE.md)" "G2: CLAUDE.md is not user text"
expect 0 "$(fixture 'x = the words are container-rootless and container-rootful' '' crates/core/domain/x/locales/en-US/messages.ftl)" "G3: axis words in a Fluent message are not flagged"
expect 0 "$(fixture 'const E: &str = "podman";' "$crate_allow" "$runtime")" "G2: an allowed crate"

# G3: axis words and runtime comparisons
expect 1 "$(fixture 'const R: &str = "container-rootful";')" "G3: an axis word literal" G3
expect 1 "$(fixture 'fn f(a: A) -> bool { a.runtime == "host" }')" "G3: runtime == a literal" G3
expect 1 "$(fixture 'fn f(a: A) -> bool { a.runtime != "host" }')" "G3: runtime != a literal" G3
expect 1 "$(fixture 'fn f(a: A) -> u8 { match a.runtime.as_str() { "host" => 0, _ => 1 } }')" "G3: a match on the runtime word" G3

# G4: variants, path-qualified
expect 1 "$(fixture 'fn f() -> Runtime { Runtime::Container(Ownership::Rootless) }')" "G4: Runtime::Container and Ownership::Rootless" G4
expect 1 "$(fixture 'fn f() -> bool { matches!(r, isolation_axes::Runtime::Host) }')" "G4: a fully qualified Runtime::Host" G4

# G5: decide
expect 1 "$(fixture 'fn f() { let _ = isolation_axes::decide(d, &facts); }')" "G5: isolation_axes::decide called" G5
expect 1 "$(fixture 'use isolation_axes::decide;')" "G5: isolation_axes::decide imported" G5
expect 1 "$(fixture 'fn f() { println!("{:?}", isolation_axes::decide(d, &facts)); }')" "G5: called inside a macro" G5

# G6: the strict zone, where no allowance is accepted
expect 1 "$(fixture 'struct S { spec: ContainerSpec }' '' crates/adapters/driving/run-cli/src/lib.rs)" "G6: a container type in a driving adapter" G6
expect 1 "$(fixture 'fn f(t: &MountTable) {}' '' crates/adapters/driven/engine-claude/src/lib.rs)" "G6: a container type in an engine adapter" G6
expect 1 "$(fixture 'fn f(l: ContainerLauncher) {}' '' crates/core/application/run-launcher/src/launch.rs)" "G6: a container type in launch.rs" G6
expect 1 "$(fixture 'const E: &str = "podman";' '' crates/adapters/driving/run-cli/src/lib.rs)" "G6: an engine word in a driving adapter" G6
expect 0 "$(fixture 'struct S { spec: ContainerSpec }' '' crates/core/application/run-launcher/src/other.rs)" "G6: a container type outside the zone"
expect 0 "$(fixture 'const E: &str = "podman";' 'crates/adapters/driving/container-cli/* | G2 | the container command group (r11 7.4)' "$cli")" "G6: container-cli is outside the zone"
expect 1 "$(fixture 'const E: &str = "podman";' 'crates/adapters/driving/run-cli/* | * | wrongly allowed' crates/adapters/driving/run-cli/src/lib.rs)" an_allow_entry_covering_a_strict_zone_file_fails
expect 0 "$(fixture 'const E: &str = "podman";' '*.test.rs | * | test: test files are not production' crates/adapters/driving/run-cli/src/lib.test.rs)" "G6: a test exemption covers a strict-zone test file"

# G9: root flags and engine sockets
expect 1 "$(fixture 'const F: &str = "--privileged";')" "G9: --privileged" G9
expect 1 "$(fixture 'const F: &str = "--cap-add=ALL";')" "G9: --cap-add" G9
expect 1 "$(fixture 'const S: &str = "/run/user/1000/podman/podman.sock";')" "G9: an engine socket" G9
expect 0 "$(fixture 'const F: &str = "--privileged";' "$crate_allow" "$runtime")" "G9: container-runtime may name them"

# G7: the seal-key variable names, nowhere in production code or user text
expect 1 "$(fixture 'const V: &str = "CTXLOOM_SEAL_KEY";')" "G7: the seal-key name in production code" G7
expect 1 "$(fixture 'const V: &str = "CTXLOOM_SEAL_KEY_PREVIOUS";')" "G7: the previous-keys name in production code" G7
expect 1 "$(fixture 'fn f() { let _ = r#"export CTXLOOM_SEAL_KEY=x"#; }')" "G7: a raw string holding the name" G7
expect 1 "$(fixture 'x = set CTXLOOM_SEAL_KEY in .env' '' crates/core/domain/x/locales/en-US/messages.ftl)" "G7: the name in a Fluent message" G7
expect 1 "$(fixture 'Set CTXLOOM_SEAL_KEY_PREVIOUS to rotate.' '' docs/guide.md)" "G7: the name in the docs" G7
expect 0 "$(fixture 'Set CTXLOOM_SEAL_KEY_PREVIOUS to rotate.' '' docs/plans/x.md)" "G7: a plan record is not user text"
expect 1 "$(fixture 'const V: &str = "CTXLOOM_SEAL_KEY";' "$crate_allow" "$runtime")" "G7: a crate allowance for all rules does not cover the names" G7
expect 0 "$(fixture '#[cfg(test)]
mod tests { const V: &str = "CTXLOOM_SEAL_KEY"; }')" "G7: a cfg(test) module"
expect 0 "$(fixture 'const V: &str = "CTXLOOM_SEAL_KEY";' '*.test.rs | * | test: test files assert on the names' crates/core/application/x/src/lib.test.rs)" "G7: a test file by path"

# G10: one place spawns, and no allowance moves it
spawner=crates/adapters/driven/container-runtime/src/spawner.rs
exec_rs=crates/adapters/driven/container-runtime/src/exec.rs
expect 1 "$(fixture 'fn f() { let _ = Command::new("x"); }' "$crate_allow" "$runtime")" "G10: Command::new outside exec.rs" G10
expect 1 "$(fixture 'fn f() { let _ = Spec::new(bin); }' "$crate_allow" "$spawner")" "G10: Spec::new outside exec.rs" G10
expect 1 "$(fixture 'fn f(c: C) { let _ = c.spawn(); }' "$crate_allow" "$spawner")" "G10: .spawn( outside exec.rs" G10
expect 1 "$(fixture 'fn f() { let _ = Command::new("x"); }
const E: &str = "podman";' "$crate_allow
crates/adapters/driven/container-runtime/* | G10 | wrongly allowed" "$runtime")" "G10: an allow entry naming G10 is refused"
expect 0 "$(fixture 'fn f() { let _ = Command::new("x"); }
const E: &str = "podman";' "$crate_allow" "$exec_rs")" "G10: exec.rs may spawn"
expect 0 "$(fixture 'const E: &str = "podman";
#[cfg(test)]
mod t { fn f() { let _ = Command::new("x"); } }' "$crate_allow" "$runtime")" "G10: test code may spawn"
expect 0 "$(fixture 'fn f() { let _ = Command::new("x"); }' '' crates/core/application/x/src/other.rs)" "G10: outside container-runtime is none of its business"

# The allow file
expect 1 "$(fixture 'struct S;' "$crate_allow" "$runtime")" every_allow_entry_matches_a_hit
expect 1 "$(fixture 'const E: &str = "podman";' "$crate_allow
crates/adapters/driven/gone/* | * | a crate that does not exist" "$runtime")" no_allow_entry_names_a_file_or_crate_that_does_not_exist
expect 1 "$(fixture 'const E: &str = "podman";' 'crates/adapters/driven/container-runtime/* | * |' "$runtime")" "an entry with no why"
expect 1 "$(fixture 'const E: &str = "podman";' 'crates/adapters/driven/container-runtime/* | G3 | the axis words only' "$runtime")" "an entry covers only its own rules"
expect 1 "$(fixture 'const E: &str = "podman";' 'crates/adapters/driven/container-runtime/* | G13 | no such rule' "$runtime")" "an entry naming no rule"

# G8b: one place builds a user map and implements the map source
maps_rs=crates/root/compose/ctxloom-compose/src/project_maps.rs
expect 1 "$(fixture 'fn f() { let _ = UserMap::chosen_in_home_layer(a, b); }')" "G8b: chosen_in_home_layer outside project_maps.rs" G8b
expect 1 "$(fixture 'impl ProjectMapSource for Mine { fn current(&self) {} }')" "G8b: another ProjectMapSource implementation" G8b
expect 1 "$(fixture 'fn f() { let _ = UserMap::for_test(a); }')" "G8b: for_test in production code" G8b
expect 1 "$(fixture 'fn f() { let _ = UserMap::chosen_in_home_layer(a); }' 'crates/core/application/x/* | G8b | wrongly allowed')" "G8b: an allow entry naming G8b is refused"
expect 0 "$(fixture 'fn f() { let _ = UserMap::chosen_in_home_layer(a, b); }
impl ProjectMapSource for Home { fn current(&self) {} }' '' "$maps_rs")" "G8b: project_maps.rs may build and implement"
expect 0 "$(fixture 'fn f() { let _ = UserMap::for_test(a); }' '' crates/core/ports/isolation-ports/src/x.test.rs)" "G8b: a test file may build a map"
expect 0 "$(fixture 'fn f() { let _ = UserMap::for_test(a); }' '' crates/core/ports/isolation-ports/src/user_map_test_support.rs)" "G8b: a test-support file may build a map"
echo "ok   containment-check selftest"
