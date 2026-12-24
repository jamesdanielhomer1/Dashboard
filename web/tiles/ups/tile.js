// The UPS: its battery, its load and how long it lasts. No settings.

import { facts, share } from "../../facts.js";
import { h } from "../../dom.js";
import { level } from "../../format.js";

const LEVELS = { online: "ok", "on battery": "critical", "battery low": "critical" };

/** "38 min", "2h 5m" */
function lasts(seconds) {
  if (seconds === null) return "–";
  const minutes = Math.round(seconds / 60);
  return minutes < 90 ? `${minutes} min` : `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

const whole = (value) => (value === null ? "–" : `${value.toFixed(0)}%`);

export default {
  title: () => "UPS",
  least: [220, 190, 460],
  metrics: () => ["ups"],

  create(body, _settings, { feed }) {
    let shown = "";
    return {
      update() {
        const { details: ups } = feed.source("ups");
        const text = JSON.stringify(ups);
        if (!ups || text === shown) return;
        shown = text;
        const watts = ups.watts === null ? "" : `, ${ups.watts.toFixed(0)} W`;
        body.replaceChildren(
          h(
            "div",
            { class: "facts" },
            facts([["Model", ups.model], ["Status", h("span", { class: `word ${LEVELS[ups.state] ?? "off"}` }, ups.state)], ["Battery", whole(ups.battery)]]),
            share(ups.battery, level("upsb", ups.battery)),
            facts([["Load", whole(ups.load) + watts], ["Runtime", lasts(ups.runtime)], ["Shuts down at", ups.ends_at === null ? "–" : `${whole(ups.ends_at)} battery`]]),
          ),
        );
      },
    };
  },
};
