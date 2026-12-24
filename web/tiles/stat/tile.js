// One metric as a large number with a scale. Settings: metric, max, warning, critical.

import { h, setText } from "../../dom.js";
import { join, level, memory, metric, storage } from "../../format.js";
import { METRICS } from "../../settings.js";

/** The number and the words around it. Memory and storage show what is free. */
export function describe(name, value, feed) {
  const { details } = feed.source(name);
  if (value === null) return { big: "–", top: "", bottom: "" };
  const now = { big: join(metric(name, value)), top: "Now", bottom: "" };
  if (name === "memp" && details?.total) {
    const free = details.total * (1 - value / 100);
    const total = memory(details.total).join(" ");
    return { big: memory(free).join(" "), top: "Free", bottom: `${value.toFixed(0)}% of ${total} used` };
  }
  if (name === "disk" && details?.free !== undefined) {
    const total = storage(details.free + details.used).join(" ");
    return { big: storage(details.free).join(" "), top: "Free", bottom: `${value.toFixed(0)}% of ${total} used` };
  }
  if (name === "cpu") {
    const load = feed.value("load");
    return { ...now, bottom: load === null ? "" : `${load.toFixed(2)} load` };
  }
  if (name === "temp" && details?.limit) return { ...now, bottom: `${details.limit}°C limit` };
  return now;
}

/** The numbers under the scale: a few round steps. */
export function stepsOf(max) {
  if (max === 90) return [0, 30, 60, 90];
  if (max === 100) return [0, 20, 40, 60, 80, 100];
  return [0, max / 2, max];
}

/** The parts of the scale to colour, as [from, to, level]. */
export function marksOf({ max, warning, critical }) {
  const end = (n) => Math.min(max, Math.max(0, n));
  const marks = [];
  if (warning !== undefined) marks.push([end(warning), end(critical ?? max), "warning"]);
  if (critical !== undefined) marks.push([end(critical), max, "critical"]);
  return marks.filter(([from, to]) => to > from);
}

export default {
  title: ({ metric: name }) => METRICS[name].name,
  least: [165, 150, 260],
  metrics: ({ metric: name }) => [name],

  create(body, settings, { feed }) {
    const name = settings.metric;
    const usual = METRICS[name];
    const limits = { max: settings.max ?? usual.max, warning: settings.warning ?? usual.warning, critical: settings.critical ?? usual.critical };
    const max = limits.max > 0 ? limits.max : 0;
    const big = h("strong");
    const top = h("span");
    const bottom = h("span", { class: "muted" });
    const fill = h("i");
    const meter = h("div", { class: "meter" }, fill);
    if (max) {
      const share = (value) => `${(value / max) * 100}%`;
      for (const [from, to, kind] of marksOf(limits)) {
        const el = h("s", { class: kind });
        el.style.left = share(from);
        el.style.width = share(to - from);
        meter.append(el);
      }
      for (const step of stepsOf(max)) {
        const el = h("small", {}, max === 90 || max === 100 ? String(step) : join(metric(name, step)));
        el.style.left = share(step);
        meter.append(el);
      }
    }
    body.append(h("div", { class: "stat" }, big, h("div", { class: "side" }, top, bottom)), max ? meter : "");
    return {
      update() {
        const value = feed.value(name) ?? feed.lastKnown(name);
        const words = describe(name, value, feed);
        setText(big, words.big);
        setText(top, words.top);
        setText(bottom, words.bottom);
        if (max) fill.style.width = `${Math.max(0, Math.min(100, ((value ?? 0) / max) * 100))}%`;
        meter.dataset.level = big.dataset.level = level(name, value, limits);
      },
    };
  },
};
