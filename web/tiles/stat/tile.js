// One metric as a large number with a scale. Settings: metric, unit, min, max, warning, critical.
// The limits are always in the usual unit of the reading.

import { cursor } from "../../cursor.js";
import { h, setText } from "../../dom.js";
import { clock, join, level, memory, metric, storage } from "../../format.js";
import { spark } from "../../plot.js";
import { METRICS } from "../../settings.js";

/** The small line shows this much, where the tile has room for it. */
const LINE = 300_000;

/** Memory and storage, as { free, used, total } in words. Nothing while the size is not known. */
function amounts(name, value, details) {
  if (name === "memp" && details?.total) {
    const used = (details.total * value) / 100;
    return { free: memory(details.total - used).join(" "), used: memory(used).join(" "), total: memory(details.total).join(" ") };
  }
  if (name !== "disk" || details?.free === undefined) return null;
  return { free: storage(details.free).join(" "), used: storage(details.used).join(" "), total: storage(details.free + details.used).join(" ") };
}

/** The number and the words around it. Memory and storage show what is free, unless `unit` says otherwise. */
export function describe(name, value, feed, unit) {
  const { details } = feed.source(name);
  if (value === null) return { big: "–", top: "", bottom: "" };
  const parts = amounts(name, value, details);
  const share = `${value.toFixed(0)}%`;
  if (parts && unit === "%") return { big: share, top: "Used", bottom: `${parts.free} of ${parts.total} free` };
  if (parts && unit === "used") return { big: parts.used, top: "Used", bottom: `${parts.free} of ${parts.total} free` };
  if (parts) return { big: parts.free, top: "Free", bottom: `${share} of ${parts.total} used` };
  const inUnit = (n) => join(metric(name, n, ["°F", "bit/s"].includes(unit) ? unit : undefined));
  const now = { big: inUnit(value), top: "Now", bottom: "" };
  if (name === "cpu") {
    const load = feed.value("load");
    return { ...now, bottom: load === null ? "" : `${load.toFixed(2)} load` };
  }
  if (name === "temp" && details?.limit) return { ...now, bottom: `${unit === "°F" ? inUnit(details.limit) : `${details.limit}°C`} limit` };
  return now;
}

/** The numbers under the scale: a few round steps. */
export function stepsOf(max, min = 0) {
  if (min !== 0) return [min, (min + max) / 2, max];
  if (max === 90) return [0, 30, 60, 90];
  if (max === 100) return [0, 20, 40, 60, 80, 100];
  return [0, max / 2, max];
}

/** The parts of the scale to colour, as [from, to, level]. */
export function marksOf({ min = 0, max, warning, critical, low }) {
  const end = (n) => Math.min(max, Math.max(min, n));
  const marks = [];
  if (low) {
    const marks = [[min, end(critical ?? min), "critical"], [end(critical ?? min), end(warning ?? min), "warning"]];
    return marks.filter(([from, to]) => to > from);
  }
  if (warning !== undefined) marks.push([end(warning), end(critical ?? max), "warning"]);
  if (critical !== undefined) marks.push([end(critical), max, "critical"]);
  return marks.filter(([from, to]) => to > from);
}

/** The scale and its colours: those of the file, or else the usual ones. */
export function limitsOf(settings) {
  const usual = METRICS[settings.metric];
  const { min = 0, max = usual.max, warning = usual.warning, critical = usual.critical } = settings;
  return { min, max, warning, critical, low: usual.low, scaled: max > min };
}

/** Where a value is on the scale, from 0 to 1. */
export const shareOf = (value, { min, max }) => Math.max(0, Math.min(1, (value - min) / (max - min)));

/** The words beside the scale. */
export function stepWords(name, step, limits, unit) {
  if (limits.min === 0 && (limits.max === 90 || limits.max === 100) && unit !== "°F") return String(step);
  return join(metric(name, step, ["°F", "bit/s"].includes(unit) ? unit : undefined));
}

export default {
  title: ({ metric: name }) => METRICS[name].name,
  least: [165, 150, 260],
  metrics: ({ metric: name }) => [name],

  create(body, settings, { feed }) {
    const name = settings.metric;
    const limits = limitsOf(settings);
    const { scaled } = limits;
    const big = h("strong");
    const top = h("span");
    const bottom = h("span", { class: "muted" });
    const fill = h("i");
    const meter = h("div", { class: "meter" }, fill);
    if (scaled) {
      const share = (value) => `${shareOf(value, limits) * 100}%`;
      for (const [from, to, kind] of marksOf(limits)) {
        const el = h("s", { class: kind });
        el.style.left = share(from);
        el.style.width = `${(shareOf(to, limits) - shareOf(from, limits)) * 100}%`;
        meter.append(el);
      }
      for (const step of stepsOf(limits.max, limits.min)) {
        const el = h("small", {}, stepWords(name, step, limits, settings.unit));
        el.style.left = share(step);
        meter.append(el);
      }
    }
    const line = h("canvas", { class: "line", "aria-hidden": "true" });
    body.append(h("div", { class: "stat" }, big, h("div", { class: "side" }, top, bottom)), line, scaled ? meter : "");
    /** What the number says: now, or at the time that someone points at in a chart. */
    function say() {
      const then = cursor.at === null ? null : feed.near(name, cursor.at);
      const value = then ?? feed.value(name) ?? feed.lastKnown(name);
      const words = describe(name, value, feed, settings.unit);
      setText(big, words.big);
      setText(top, then === null ? words.top : clock(cursor.at));
      setText(bottom, words.bottom);
      if (scaled) fill.style.width = `${shareOf(value ?? limits.min, limits) * 100}%`;
      meter.dataset.level = big.dataset.level = level(name, value, limits);
    }

    const unfollow = cursor.follow(say);
    return {
      stop: unfollow,
      update() {
        const from = (feed.serverNow(performance.now()) ?? 0) - LINE;
        const lately = feed.points(name, from).flatMap(([, value]) => value ?? []);
        spark(line, lately, { colour: "--line1", least: scaled ? (limits.max - limits.min) * 0.15 : 0 });
        say();
      },
    };
  },
};
