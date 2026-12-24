// The list of tile types. To add one: copy a tile's folder, then add it here, to
// crates/mainlib/src/assets.rs, and with its settings to crates/mainlib/src/dashboards/layout.rs.
//
// A tile exports:
//   title(settings)           its name when the file gives none
//   least                     smallest [width, height]; with a third number, the tile grows with
//                             its content up to that height
//   metrics(settings)          the metrics it needs; without any of them it is not offered
//   create(body, settings, page)  fills `body` and returns { update(), stop?() }
// `page` holds { feed, server, stale(), openPlugin(id, what) }. update() runs after every
// reading, and may return { problem } when the tile has a source of its own that fails.
// Tiles that belong to a plugin all use plugin/tile.js.

import audit from "./audit/tile.js";
import chart from "./chart/tile.js";
import filesystems from "./filesystems/tile.js";
import stat from "./stat/tile.js";
import system from "./system/tile.js";

export const TILES = { audit, chart, filesystems, stat, system };
