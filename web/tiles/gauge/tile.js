// One metric on a round scale. Settings: metric, unit, min, max, warning, critical.
// The limits are always in the usual unit of the reading.

import { h, setText, shape } from "../../dom.js";
import { level } from "../../format.js";
import { METRICS } from "../../settings.js";
import { describe, limitsOf, marksOf, shareOf, stepWords } from "../stat/tile.js";

const RADIUS = 80;
/** The scale is open below, a quarter of the way round. */
const SWEEP = 270;

/** A piece of the circle between two places on the scale, each from 0 to 1. */
export function arc(from, to, radius = RADIUS) {
  const at = (share) => {
    const angle = ((share * SWEEP - SWEEP / 2) * Math.PI) / 180;
    return `${(100 + radius * Math.sin(angle)).toFixed(2)} ${(100 - radius * Math.cos(angle)).toFixed(2)}`;
  };
  const large = (to - from) * SWEEP > 180 ? 1 : 0;
  return `M${at(from)}A${radius} ${radius} 0 ${large} 1 ${at(to)}`;
}

export default {
  title: ({ metric: name }) => METRICS[name].name,
  least: [165, 205],
  metrics: ({ metric: name }) => [name],

  create(body, settings, { feed }) {
    const name = settings.metric;
    const limits = limitsOf(settings);
    const big = h("strong");
    const top = h("span");
    const bottom = h("span", { class: "muted" });
    const words = h("div", { class: "middle-words" }, top, big, bottom);
    if (!limits.scaled) {
      body.append(h("div", { class: "dial" }, words), h("p", { class: "note" }, "Give it an end of the scale in its settings."));
    }
    const fill = shape("path", { class: "fill" });
    if (limits.scaled) {
      const share = (value) => shareOf(value, limits);
      const marks = marksOf(limits).map(([from, to, kind]) => shape("path", { class: `mark ${kind}`, d: arc(share(from), share(to), RADIUS + 12) }));
      const ends = [[43, limits.min], [157, limits.max]].map(([x, step]) => shape("text", { x, y: 174 }, stepWords(name, step, limits, settings.unit)));
      const dial = shape("svg", { viewBox: "0 0 200 180", "aria-hidden": "true" }, shape("path", { class: "track", d: arc(0, 1) }), marks, fill, ends);
      body.append(h("div", { class: "dial" }, dial, words));
    }
    return {
      update() {
        const value = feed.value(name) ?? feed.lastKnown(name);
        const said = describe(name, value, feed, settings.unit);
        setText(big, said.big);
        setText(top, said.top);
        setText(bottom, said.bottom);
        big.dataset.level = level(name, value, limits);
        fill.setAttribute("class", `fill ${big.dataset.level}`);
        const share = value === null ? 0 : shareOf(value, limits);
        // A line without length would still be drawn as a dot.
        fill.setAttribute("d", limits.scaled && share > 0.002 ? arc(0, share) : "");
      },
    };
  },
};
