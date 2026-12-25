//! The web files, built into the program.

/// Path, content type and content of every file. Add new files here.
const FILES: &[(&str, &str, &[u8])] = &[
    ("/", HTML, include_bytes!("../../../web/index.html")),
    ("/style.css", CSS, include_bytes!("../../../web/style.css")),
    (
        "/icon.svg",
        "image/svg+xml",
        include_bytes!("../../../web/icon.svg"),
    ),
    (
        "/fonts/hanken-grotesk.woff2",
        "font/woff2",
        include_bytes!("../../../web/fonts/hanken-grotesk.woff2"),
    ),
    (
        "/fonts/ibm-plex-mono.woff2",
        "font/woff2",
        include_bytes!("../../../web/fonts/ibm-plex-mono.woff2"),
    ),
    (
        "/fonts/ibm-plex-mono-bold.woff2",
        "font/woff2",
        include_bytes!("../../../web/fonts/ibm-plex-mono-bold.woff2"),
    ),
    (
        "/fonts/archivo.woff2",
        "font/woff2",
        include_bytes!("../../../web/fonts/archivo.woff2"),
    ),
    (
        "/fonts/arimo.woff2",
        "font/woff2",
        include_bytes!("../../../web/fonts/arimo.woff2"),
    ),
    (
        "/fonts/libre-franklin.woff2",
        "font/woff2",
        include_bytes!("../../../web/fonts/libre-franklin.woff2"),
    ),
    (
        "/fonts/ibm-plex-sans.woff2",
        "font/woff2",
        include_bytes!("../../../web/fonts/ibm-plex-sans.woff2"),
    ),
    (
        "/fonts/b612.woff2",
        "font/woff2",
        include_bytes!("../../../web/fonts/b612.woff2"),
    ),
    (
        "/fonts/b612-bold.woff2",
        "font/woff2",
        include_bytes!("../../../web/fonts/b612-bold.woff2"),
    ),
    (
        "/fonts/atkinson-hyperlegible.woff2",
        "font/woff2",
        include_bytes!("../../../web/fonts/atkinson-hyperlegible.woff2"),
    ),
    (
        "/fonts/atkinson-hyperlegible-bold.woff2",
        "font/woff2",
        include_bytes!("../../../web/fonts/atkinson-hyperlegible-bold.woff2"),
    ),
    ("/app.js", JS, include_bytes!("../../../web/app.js")),
    ("/agents.js", JS, include_bytes!("../../../web/agents.js")),
    ("/api.js", JS, include_bytes!("../../../web/api.js")),
    ("/account.js", JS, include_bytes!("../../../web/account.js")),
    (
        "/dashboards.js",
        JS,
        include_bytes!("../../../web/dashboards.js"),
    ),
    ("/editor.js", JS, include_bytes!("../../../web/editor.js")),
    ("/grid.js", JS, include_bytes!("../../../web/grid.js")),
    ("/layout.js", JS, include_bytes!("../../../web/layout.js")),
    ("/term.js", JS, include_bytes!("../../../web/term.js")),
    ("/theme.js", JS, include_bytes!("../../../web/theme.js")),
    ("/things.js", JS, include_bytes!("../../../web/things.js")),
    ("/search.js", JS, include_bytes!("../../../web/search.js")),
    ("/table.js", JS, include_bytes!("../../../web/table.js")),
    ("/menu.js", JS, include_bytes!("../../../web/menu.js")),
    ("/view.js", JS, include_bytes!("../../../web/view.js")),
    ("/yaml.js", JS, include_bytes!("../../../web/yaml.js")),
    (
        "/tiles/frame.js",
        JS,
        include_bytes!("../../../web/tiles/frame.js"),
    ),
    (
        "/tiles/plugin/tile.js",
        JS,
        include_bytes!("../../../web/tiles/plugin/tile.js"),
    ),
    ("/plugins.js", JS, include_bytes!("../../../web/plugins.js")),
    ("/kit.js", JS, include_bytes!("../../../web/kit.js")),
    ("/updates.js", JS, include_bytes!("../../../web/updates.js")),
    ("/doing.js", JS, include_bytes!("../../../web/doing.js")),
    ("/dom.js", JS, include_bytes!("../../../web/dom.js")),
    ("/format.js", JS, include_bytes!("../../../web/format.js")),
    ("/live.js", JS, include_bytes!("../../../web/live.js")),
    ("/panel.js", JS, include_bytes!("../../../web/panel.js")),
    (
        "/security.js",
        JS,
        include_bytes!("../../../web/security.js"),
    ),
    ("/plot.js", JS, include_bytes!("../../../web/plot.js")),
    (
        "/settings.js",
        JS,
        include_bytes!("../../../web/settings.js"),
    ),
    (
        "/tiles/index.js",
        JS,
        include_bytes!("../../../web/tiles/index.js"),
    ),
    (
        "/tiles/updates/tile.js",
        JS,
        include_bytes!("../../../web/tiles/updates/tile.js"),
    ),
    (
        "/tiles/gauge/tile.js",
        JS,
        include_bytes!("../../../web/tiles/gauge/tile.js"),
    ),
    (
        "/tiles/containers/tile.js",
        JS,
        include_bytes!("../../../web/tiles/containers/tile.js"),
    ),
    (
        "/tiles/actions/tile.js",
        JS,
        include_bytes!("../../../web/tiles/actions/tile.js"),
    ),
    (
        "/tiles/terminal/tile.js",
        JS,
        include_bytes!("../../../web/tiles/terminal/tile.js"),
    ),
    (
        "/tiles/detail/tile.js",
        JS,
        include_bytes!("../../../web/tiles/detail/tile.js"),
    ),
    ("/cursor.js", JS, include_bytes!("../../../web/cursor.js")),
    ("/facts.js", JS, include_bytes!("../../../web/facts.js")),
    (
        "/tiles/gpu/tile.js",
        JS,
        include_bytes!("../../../web/tiles/gpu/tile.js"),
    ),
    (
        "/tiles/script/tile.js",
        "text/javascript",
        include_bytes!("../../../web/tiles/script/tile.js"),
    ),
    (
        "/tiles/heatmap/tile.js",
        JS,
        include_bytes!("../../../web/tiles/heatmap/tile.js"),
    ),
    (
        "/tiles/heatmap/year.js",
        JS,
        include_bytes!("../../../web/tiles/heatmap/year.js"),
    ),
    (
        "/tiles/processes/tile.js",
        JS,
        include_bytes!("../../../web/tiles/processes/tile.js"),
    ),
    (
        "/tiles/shares/tile.js",
        JS,
        include_bytes!("../../../web/tiles/shares/tile.js"),
    ),
    (
        "/tiles/timeline/states.js",
        JS,
        include_bytes!("../../../web/tiles/timeline/states.js"),
    ),
    (
        "/tiles/timeline/tile.js",
        JS,
        include_bytes!("../../../web/tiles/timeline/tile.js"),
    ),
    ("/alerts.js", JS, include_bytes!("../../../web/alerts.js")),
    (
        "/composer.js",
        JS,
        include_bytes!("../../../web/composer.js"),
    ),
    (
        "/tiles/live/tile.js",
        JS,
        include_bytes!("../../../web/tiles/live/tile.js"),
    ),
    (
        "/tiles/live/views.js",
        JS,
        include_bytes!("../../../web/tiles/live/views.js"),
    ),
    (
        "/happened.js",
        JS,
        include_bytes!("../../../web/happened.js"),
    ),
    (
        "/tiles/alerts/tile.js",
        JS,
        include_bytes!("../../../web/tiles/alerts/tile.js"),
    ),
    (
        "/tiles/ups/tile.js",
        JS,
        include_bytes!("../../../web/tiles/ups/tile.js"),
    ),
    (
        "/tiles/drives/tile.js",
        JS,
        include_bytes!("../../../web/tiles/drives/tile.js"),
    ),
    (
        "/tiles/launcher/tile.js",
        JS,
        include_bytes!("../../../web/tiles/launcher/tile.js"),
    ),
    (
        "/tiles/logs/lines.js",
        JS,
        include_bytes!("../../../web/tiles/logs/lines.js"),
    ),
    (
        "/tiles/logs/tile.js",
        JS,
        include_bytes!("../../../web/tiles/logs/tile.js"),
    ),
    (
        "/tiles/pools/tile.js",
        JS,
        include_bytes!("../../../web/tiles/pools/tile.js"),
    ),
    (
        "/tiles/vms/tile.js",
        JS,
        include_bytes!("../../../web/tiles/vms/tile.js"),
    ),
    (
        "/tiles/services/tile.js",
        JS,
        include_bytes!("../../../web/tiles/services/tile.js"),
    ),
    (
        "/tiles/status/tile.js",
        JS,
        include_bytes!("../../../web/tiles/status/tile.js"),
    ),
    (
        "/tiles/timers/tile.js",
        JS,
        include_bytes!("../../../web/tiles/timers/tile.js"),
    ),
    (
        "/tiles/audit/tile.js",
        JS,
        include_bytes!("../../../web/tiles/audit/tile.js"),
    ),
    (
        "/tiles/chart/tile.js",
        JS,
        include_bytes!("../../../web/tiles/chart/tile.js"),
    ),
    (
        "/tiles/filesystems/tile.js",
        JS,
        include_bytes!("../../../web/tiles/filesystems/tile.js"),
    ),
    (
        "/tiles/stat/tile.js",
        JS,
        include_bytes!("../../../web/tiles/stat/tile.js"),
    ),
    (
        "/tiles/system/tile.js",
        JS,
        include_bytes!("../../../web/tiles/system/tile.js"),
    ),
];

const HTML: &str = "text/html; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";

/// Content type and content for a path.
pub fn find(path: &str) -> Option<(&'static str, &'static [u8])> {
    FILES
        .iter()
        .find(|(name, _, _)| *name == path)
        .map(|(_, kind, content)| (*kind, *content))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeSet, fs, path::Path};

    fn walk(folder: &Path, root: &Path, found: &mut BTreeSet<String>) {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            let path = entry.path();
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .to_string();
            if path.is_dir() {
                walk(&path, root, found);
            } else if !name.ends_with(".test.js") && !name.ends_with(".txt") {
                let is_page = name == "index.html";
                found.insert(if is_page {
                    "/".into()
                } else {
                    format!("/{name}")
                });
            }
        }
    }

    #[test]
    fn every_web_file_is_built_in() {
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../web"));
        let mut on_disk = BTreeSet::new();
        walk(root, root, &mut on_disk);
        let built_in = FILES.iter().map(|(name, _, _)| name.to_string()).collect();
        assert_eq!(on_disk, built_in);
        assert!(find("/../Cargo.toml").is_none());
        assert_eq!(find("/app.js").unwrap().0, JS);
    }

    #[test]
    fn no_sample_data_reaches_the_program() {
        for (name, kind, content) in FILES {
            if kind.starts_with("text/") {
                let text = String::from_utf8_lossy(content).to_lowercase();
                for word in ["simulated", "mock", "jellyfin", "demo data", "math.random"] {
                    assert!(!text.contains(word), "{name} contains {word:?}");
                }
            }
        }
    }
}
