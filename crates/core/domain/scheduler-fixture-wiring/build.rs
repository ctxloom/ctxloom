//! The wiring layer of the dummy's policies (their interfaces, markers and refusal choices),
//! their adapters and registration, generated alone into `OUT_DIR`: the scheduler's and the
//! dummy's packages are read at their crates' public domain layers. Generated code is never
//! committed.

const PROTOS: &[&str] = &[
    "io/angzarr/scheduler/v1/scheduler.proto",
    "io/angzarr/scheduler/fixture/v1/fixture.proto",
    "io/angzarr/scheduler/fixture/policies/v1/policies.proto",
];
const DOMAIN: &[(&str, &str)] = &[
    ("io.angzarr.scheduler.v1", "::scheduler::domain"),
    (
        "io.angzarr.scheduler.fixture.v1",
        "::scheduler_fixture::domain",
    ),
];

fn main() -> Result<(), angzarr_build::BuildError> {
    println!("cargo:rerun-if-changed=../../../../proto/io/angzarr/scheduler");
    let includes =
        angzarr_build::Includes::vendored(&["../../../../proto"], "../../../../proto/third_party");
    angzarr_build::policies(PROTOS, &includes, DOMAIN)
}
