// The list of tile types. To add one: copy a tile's folder, then add it here and to
// crates/mainlib/src/assets.rs.
//
// A tile exports:
//   metrics(settings)          the metrics it needs; without any of them it is not offered
//   create(body, settings, page)  fills `body` and returns { update(), stop?() }
// `page` holds { feed, server, stale() }. update() runs after every reading.

import audit from "./audit/tile.js";
import chart from "./chart/tile.js";
import filesystems from "./filesystems/tile.js";
import stat from "./stat/tile.js";
import system from "./system/tile.js";

export const TILES = { audit, chart, filesystems, stat, system };
