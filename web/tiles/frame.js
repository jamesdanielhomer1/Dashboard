// Runs one tile. A tile that fails shows its own error and can be tried again; nothing
// outside it notices.

import { unseen } from "../alerts.js";
import { h } from "../dom.js";
import { METRICS, SOURCES } from "../settings.js";
import { TILES } from "./index.js";
import pluginTile from "./plugin/tile.js";

/** A tile named plugin/tile is filled by that plugin, or says why it is not. */
const typeOf = ({ type }) => TILES[type] ?? (type?.includes("/") ? pluginTile : undefined);

export const titleOf = (settings, feed) => settings.title || typeOf(settings)?.title(settings, feed) || settings.type;

/** The smallest useful size. */
export function leastOf(settings) {
  const type = typeOf(settings);
  return type?.leastOf?.(settings) ?? type?.least ?? [200, 120];
}

const metricsOf = (settings) => typeOf(settings)?.metrics(settings) ?? [];

/** Whether this server has something for the tile to show. */
export function offered(settings, feed) {
  const names = metricsOf(settings);
  return names.length === 0 || names.some((name) => feed.source(name).state !== "absent");
}

/** Whether the tile's `only_when` holds. While a reading is missing, the last one counts. */
export function wanted({ only_when: when }, feed) {
  if (!when) return true;
  if (when === "alerts") return unseen(feed).length > 0;
  if (when === "ups") return ["on battery", "battery low"].includes(feed.source("ups").details?.state);
  const value = feed.value(when.metric) ?? feed.lastKnown(when.metric);
  if (value === null) return false;
  return when.is === "above" ? value > when.value : value < when.value;
}

/** Starts a tile. Returns { el, update, stop, showing }; `showing` is what a log tile has on screen, and update() returns { problem, old }. */
export function startTile(settings, page) {
  const tile = typeOf(settings);
  // What was never here is not a problem. What disappears later is.
  const names = metricsOf(settings).filter((name) => page.feed.source(name).state !== "absent");
  const el = h("div", { class: `body ${settings.type.includes("/") ? "plugin" : settings.type}` });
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
      el.append(h("p", { class: "muted" }, "This kind of tile is not known here."));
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
    let own;
    try {
      own = made?.update();
    } catch (error) {
      fail(error);
    }
    const [name, source] = names.map((n) => [n, page.feed.source(n)]).find(([, s]) => s.state === "error" || s.state === "absent") ?? [];
    const words = source && (source.error ?? "this server no longer reports it");
    if (own?.problem) return { problem: own.problem, old: true };
    return { problem: source ? `${METRICS[name]?.name ?? SOURCES[name]}: ${words}` : "", old: page.stale() || Boolean(source) };
  }

  begin();
  return {
    el,
    update,
    stop,
    get showing() {
      return made?.showing;
    },
  };
}
