// The list of tile types. To add one: copy a tile's folder, then add it here, to
// crates/mainlib/src/assets.rs, and with its settings to crates/mainlib/src/dashboards/layout.rs.
//
// A tile exports:
//   title(settings, feed)      its name when the file gives none; `feed` may be missing
//   least                     smallest [width, height]; with a third number, the tile grows with
//                             its content up to that height
//   leastOf(settings)         the same where it depends on the settings, optional
//   metrics(settings)          the metrics or sources it needs; without any of them it is not offered
//   create(body, settings, page)  fills `body` and returns { update(), stop?() }
// `page` holds { feed, server, stale(), picked, pick(of), openTerminal(of), openPlugin(id, what), openUpdates(name) }.
// `picked` is what the person selected, such as "container:films", or null. update() runs after
// every reading, and may return { problem } when the tile has a source of its own that fails.
// Tiles that belong to a plugin all use plugin/tile.js.

import actions from "./actions/tile.js";
import alerts from "./alerts/tile.js";
import audit from "./audit/tile.js";
import chart from "./chart/tile.js";
import containers from "./containers/tile.js";
import detail from "./detail/tile.js";
import drives from "./drives/tile.js";
import filesystems from "./filesystems/tile.js";
import gauge from "./gauge/tile.js";
import gpu from "./gpu/tile.js";
import heatmap from "./heatmap/tile.js";
import launcher from "./launcher/tile.js";
import live from "./live/tile.js";
import logs from "./logs/tile.js";
import pools from "./pools/tile.js";
import processes from "./processes/tile.js";
import script from "./script/tile.js";
import services from "./services/tile.js";
import shares from "./shares/tile.js";
import stat from "./stat/tile.js";
import status from "./status/tile.js";
import system from "./system/tile.js";
import terminal from "./terminal/tile.js";
import timeline from "./timeline/tile.js";
import timers from "./timers/tile.js";
import ups from "./ups/tile.js";
import updates from "./updates/tile.js";
import vms from "./vms/tile.js";

export const TILES = { actions, alerts, audit, chart, containers, detail, drives, filesystems, gauge, gpu, heatmap, launcher, live, logs, pools, processes, script, services, shares, stat, status, system, terminal, timeline, timers, updates, ups, vms };
