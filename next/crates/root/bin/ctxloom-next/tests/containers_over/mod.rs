//! The commands' ports over the machine's runtimes, as the attack suite makes them: the check of the wall is a test of ours and no command
//! of the program, so the tests that make it build what the program builds for `container build`.

use std::path::Path;
use std::sync::Arc;

use container_app::{Containers, WayPorts, WaySettings};
use container_host::{
    FileOwners, FileRecordedImages, FileRecords, FileRunFiles, HostAddresses, HostBeacons,
    HostReleases, HostRuntimes,
};
use container_ports::fakes::FakeProject;
use container_ports::Proxies;
use file_system::Fs;
use process_env::EnvSnapshot;
use proxy_smokescreen::Smokescreen;

/// The ports over the runtimes that `vars` (the `PATH` among them) find, keeping what they make under `root`.
pub fn containers<'a>(
    root: &Path,
    project: &Path,
    vars: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Containers {
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("the fs"));
    let env = Arc::new(EnvSnapshot::of(vars));
    Containers {
        runtimes: Arc::new(HostRuntimes::from_env(
            Arc::clone(&fs),
            Arc::clone(&env),
            root.join("scratch"),
        )),
        owners: Arc::new(FileOwners::new(Arc::clone(&fs), root.join("owners"))),
        project: Arc::new(FakeProject {
            folder: project.to_path_buf(),
            devcontainer: None,
            trusted: true,
        }),
        addresses: Arc::new(HostAddresses::new(Arc::clone(&fs))),
        beacons: Arc::new(HostBeacons),
        way: WayPorts {
            proxies: Proxies::new(vec![Arc::new(Smokescreen)], "smokescreen"),
            files: Arc::new(FileRunFiles::new(Arc::clone(&fs), root.join("way"))),
            releases: Arc::new(HostReleases::new(
                Arc::clone(&fs),
                root.join("scratch"),
                std::env::join_paths(env.search_path()).unwrap_or_default(),
            )),
            records: Arc::new(FileRecords::new(Arc::clone(&fs), root.join("records"))),
            images: Arc::new(FileRecordedImages::new(fs, root.join("proxy-images"))),
            settings: WaySettings::default(),
            image_prefix: "ctxloom-next-proxy".to_owned(),
            base_tag: container_app::OWN_BASE_TAG.to_owned(),
        },
    }
}
