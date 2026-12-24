//! What runs on this server: services, containers, pools and drives, and the services a person
//! uses. Each is a source of its own, like those in `sources/`.

pub mod launcher;
pub mod probe;
pub mod services;
pub mod times;

use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use serde_json::Value;

use crate::{
    defaults,
    sources::Source,
    watch::{Look, Watched},
};

/// What was seen last, for the launcher, which builds on the others.
#[derive(Default)]
pub struct Seen {
    pub services: Mutex<Option<Vec<services::Service>>>,
    /// The list from `watch/docker.rs`. Null if Docker is not here.
    pub containers: Mutex<Option<Value>>,
    /// Why the last look at the containers failed. The list is then an old one, or missing.
    pub trouble: Mutex<Option<String>>,
}

/// All of them. `watcher` is the socket of the watcher, and `file` is `services.yaml`.
pub fn all(root: &Path, watcher: &Path, file: &Path) -> Vec<Box<dyn Source>> {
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
        };
        Box::new(Watched::new(name, look, every, watcher.into(), tell))
    };
    vec![
        Box::new(services::Services::new(root, seen.clone())),
        watched("containers", Look::Containers, defaults::READ_EVERY),
        watched("pools", Look::Pools, defaults::POOLS_EVERY),
        watched("drives", Look::Drives, defaults::POOLS_EVERY),
        Box::new(launcher::Launcher::new(file, seen.clone())),
    ]
}
