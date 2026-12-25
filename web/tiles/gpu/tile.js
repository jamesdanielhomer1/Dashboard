// Graphics cards: how busy they are, their memory, heat and power. No settings.

import { facts, share } from "../../facts.js";
import { h } from "../../dom.js";
import { join, level, memory, outOf } from "../../format.js";

const whole = (value, unit) => (value === null ? "–" : `${value.toFixed(0)}${unit}`);

function card({ name, load, memory_used: used, memory: all, temperature, power }) {
  return [
    facts([["Card", name], ["Load", whole(load, "%")]]),
    share(load, level("gpu", load)),
    all ? [facts([["Memory", used === null ? `– of ${join(memory(all))}` : outOf(memory(used), memory(all))]]), share(used === null ? null : (used / all) * 100)] : [],
    facts([["Temperature", whole(temperature, "°C")], ["Power", whole(power, " W")]]),
  ];
}

export default {
  title: () => "Graphics card",
  least: [220, 200, 460],
  metrics: () => ["gpus"],

  create(body, _settings, { feed }) {
    let shown = "";
    return {
      update() {
        const { details } = feed.source("gpus");
        const text = JSON.stringify(details);
        if (!details || text === shown) return;
        shown = text;
        body.replaceChildren(h("div", { class: "facts" }, details.cards.map(card), facts([["Videos it works on", String(details.transcodes)]])));
      },
    };
  },
};
