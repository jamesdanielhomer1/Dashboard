// One metric as a large number with a scale. Settings: metric.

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

export default {
  metrics: ({ metric: name }) => [name],

  create(body, { metric: name }, { feed }) {
    const { max, warning, critical } = METRICS[name];
    const big = h("strong");
    const top = h("span");
    const bottom = h("span", { class: "muted" });
    const fill = h("i");
    const meter = h("div", { class: "meter" }, fill);
    if (max) {
      const share = (value) => `${(value / max) * 100}%`;
      const mark = (from, to, kind) => {
        const el = h("s", { class: kind });
        el.style.left = share(from);
        el.style.width = share(to - from);
        return el;
      };
      meter.append(mark(warning, critical, "warning"), mark(critical, max, "critical"));
      const steps = max === 90 ? [0, 30, 60, 90] : [0, 20, 40, 60, 80, 100];
      for (const step of steps) {
        const el = h("small", {}, String(step));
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
        fill.style.width = `${Math.min(100, ((value ?? 0) / max) * 100)}%`;
        meter.dataset.level = level(name, value);
      },
    };
  },
};
