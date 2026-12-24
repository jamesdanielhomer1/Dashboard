// Runs one tile. A tile that fails shows its own error and can be tried again; nothing
// outside it notices.

import { h } from "../dom.js";
import { METRICS, SOURCES } from "../settings.js";
import { TILES } from "./index.js";

export const titleOf = (settings) => settings.title || TILES[settings.type]?.title(settings) || settings.type;

/** The smallest useful size. Tiles of plugins that are not here only show a sentence. */
export const leastOf = (settings) => TILES[settings.type]?.least ?? [200, 120];

const metricsOf = (settings) => TILES[settings.type]?.metrics(settings) ?? [];

/** Whether this server has something for the tile to show. */
export function offered(settings, feed) {
  const names = metricsOf(settings);
  return names.length === 0 || names.some((name) => feed.source(name).state !== "absent");
}

/** Whether the tile's `only_when` holds. While a reading is missing, the last one counts. */
export function wanted({ only_when: when }, feed) {
  if (!when) return true;
  const value = feed.value(when.metric) ?? feed.lastKnown(when.metric);
  if (value === null) return false;
  return when.is === "above" ? value > when.value : value < when.value;
}

/** Starts a tile. Returns { el, update, stop }; update() returns { problem, old }. */
export function startTile(settings, page) {
  const tile = TILES[settings.type];
  // What was never here is not a problem. What disappears later is.
  const names = metricsOf(settings).filter((name) => page.feed.source(name).state !== "absent");
  const el = h("div", { class: `body ${settings.type.replace("/", " ")}` });
  let made;

  function fail(error) {
    console.error(titleOf(settings), error);
    stop();
    el.replaceChildren(
      h("div", { class: "broken", role: "alert" }, h("p", {}, "This tile stopped working. The rest of the dashboard is fine."), h("p", { class: "muted" }, String(error?.message ?? error)), h("button", { class: "button", onclick: begin }, "Try again")),
    );
  }

  function begin() {
    el.replaceChildren();
    if (!tile) {
      el.append(h("p", { class: "muted" }, `This tile belongs to the plugin ${settings.type.split("/")[0]}, which is not on this server.`));
      return;
    }
    if (!offered(settings, page.feed)) {
      el.append(h("p", { class: "muted" }, "This server does not have what this tile shows, so it is only visible while you edit."));
      return;
    }
    try {
      made = tile.create(el, settings, page);
      made.update();
    } catch (error) {
      fail(error);
    }
  }

  function stop() {
    try {
      made?.stop?.();
    } catch (error) {
      console.error(titleOf(settings), error);
    }
    made = undefined;
  }

  function update() {
    try {
      made?.update();
    } catch (error) {
      fail(error);
    }
    const [name, source] = names.map((n) => [n, page.feed.source(n)]).find(([, s]) => s.state === "error" || s.state === "absent") ?? [];
    const words = source && (source.error ?? "this server no longer reports it");
    return { problem: source ? `${METRICS[name]?.name ?? SOURCES[name]}: ${words}` : "", old: page.stale() || Boolean(source) };
  }

  begin();
  return { el, update, stop };
}
