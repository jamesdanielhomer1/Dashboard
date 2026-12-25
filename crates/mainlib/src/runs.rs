//! What runs on this server: services, containers, processes, pools and drives, and the services
//! a person uses. Each is a source of its own, like those in `sources/`.

pub mod images;
pub mod launcher;
pub mod probe;
pub mod processes;
pub mod services;
pub mod times;
pub mod updates;

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use serde_json::Value;

use crate::{
    defaults,
    sources::Source,
    watch::{Look, Watched, gpu},
};

/// What was seen last, for the launcher, which builds on the others.
#[derive(Default)]
pub struct Seen {
    pub services: Mutex<Option<Vec<services::Service>>>,
    /// The list from `watch/docker.rs`. Null if Docker is not here.
    pub containers: Mutex<Option<Value>>,
    /// The list from `watch/vms.rs`. Null if libvirt is not here.
    pub vms: Mutex<Option<Value>>,
    /// Why the last look at the containers failed. The list is then an old one, or missing.
    pub trouble: Mutex<Option<String>>,
    /// The same for the virtual machines.
    pub vms_trouble: Mutex<Option<String>>,
}

/// All of them. `watcher` is the socket of the watcher, and `file` is `services.yaml`.
/// `check_images` says whether to look for newer images.
pub fn all(
    root: &Path,
    watcher: &Path,
    file: &Path,
    check_images: impl Fn() -> bool + Send + 'static,
) -> Vec<Box<dyn Source>> {
    let seen = Arc::new(Seen::default());
    let watched = |name, look, every| {
        let seen = seen.clone();
        let tell = move |found: Result<&Value, &str>| {
            if look == Look::Containers {
                *seen.trouble.lock().unwrap() = found.err().map(str::to_string);
                if let Ok(found) = found {
                    *seen.containers.lock().unwrap() = Some(found.clone());
                }
            }
            if look == Look::Vms {
                *seen.vms_trouble.lock().unwrap() = found.err().map(str::to_string);
                if let Ok(found) = found {
                    *seen.vms.lock().unwrap() = Some(found.clone());
                }
            }
        };
        Watched::new(name, look, every, watcher.into(), tell)
    };
    let gpus = watched("gpus", Look::Gpus, defaults::GPU_EVERY);
    vec![
        Box::new(services::Services::new(root, seen.clone())),
        Box::new(watched(
            "containers",
            Look::Containers,
            defaults::READ_EVERY,
        )),
        Box::new(watched("pools", Look::Pools, defaults::POOLS_EVERY)),
        Box::new(watched("drives", Look::Drives, defaults::POOLS_EVERY)),
        Box::new(launcher::Launcher::new(file, seen.clone())),
        Box::new(updates::Updates::new(root)),
        Box::new(processes::Processes::new(root)),
        Box::new(watched("shares", Look::Shares, defaults::POOLS_EVERY)),
        Box::new(watched("vms", Look::Vms, defaults::VMS_EVERY)),
        Box::new(gpus.with(&["gpu", "gput"], gpu::values)),
        Box::new(images::Images::new(seen, Box::new(check_images))),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::Reading;

    #[test]
    fn each_source_has_a_name_a_pace_and_no_numbers() {
        let dir = crate::testing::temp_dir();
        let mut all = all(
            &dir,
            &dir.join("watch.sock"),
            &dir.join("services.yaml"),
            || false,
        );
        let names: Vec<_> = all.iter().map(|source| source.name()).collect();
        assert_eq!(
            names,
            [
                "services",
                "containers",
                "pools",
                "drives",
                "launcher",
                "updates",
                "processes",
                "shares",
                "vms",
                "gpus",
                "images"
            ]
        );
        for source in &all {
            let expected: &[&str] = match source.name() {
                "gpus" => &["gpu", "gput"],
                _ => &[],
            };
            assert_eq!(source.metrics(), expected, "{}", source.name());
            assert!(source.every() >= defaults::LAUNCHER_EVERY);
            assert!(source.retry() >= defaults::READ_EVERY);
        }
        // The launcher hears that the containers cannot be seen, and nothing about pools.
        assert_eq!(all[4].read(), Ok(Reading::Starting));
        assert!(all[2].read().is_err());
        assert_eq!(all[4].read(), Ok(Reading::Starting));
        assert!(all[1].read().is_err());
        assert!(matches!(all[4].read(), Ok(Reading::Ready { .. })));
    }
}
