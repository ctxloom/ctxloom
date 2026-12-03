use std::sync::Arc;

use process_env::EnvSnapshot;

use super::ProbedHosts;
use crate::container_launcher::{errmsg, ContainerHosts};

#[test]
fn a_machine_with_no_container_engine_has_no_host_for_a_child() {
    let dir = file_system::Rooted::temp().expect("a root");
    let empty = dir.root().display().to_string();
    let env = Arc::new(EnvSnapshot::of([("PATH", empty.as_str())]));
    let hosts = ProbedHosts::over(Arc::new(dir), env);
    assert_eq!(hosts.host_for("opencode").unwrap_err(), errmsg::NO_ENGINE);
}
