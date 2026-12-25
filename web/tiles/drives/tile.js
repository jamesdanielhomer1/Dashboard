// The drives of the server and their health. No settings.

import { thingMenu } from "../../doing.js";
import { h, icon } from "../../dom.js";
import { DRIVE_HEAT } from "../../settings.js";
import { createTable, emptyWords } from "../../table.js";
import { levelOf, listOf } from "../../things.js";

/** What the drive says about itself, in one or a few words. */
export function healthOf({ state, why, test }) {
  if (test !== null) return `test ${test}%`;
  const words = { healthy: "passed", failing: "failed", asleep: "–", warning: why ?? "look at it" };
  return h("span", { class: `word ${levelOf(state)}` }, words[state] ?? state);
}

function heatOf({ kind, temperature }) {
  if (temperature === null) return "–";
  const [warning, critical] = DRIVE_HEAT[kind] ?? DRIVE_HEAT.SSD;
  return h("span", { class: `word ${temperature >= critical ? "critical" : temperature >= warning ? "warning" : ""}` }, `${temperature}°C`);
}

export default {
  title: () => "Drives",
  least: [270, 170],
  metrics: () => ["drives"],

  create(body, _settings, page) {
    const table = createTable(body, page, {
      label: "Drives",
      kind: "drive",
      columns: [
        { name: "Drive", class: "name", of: (d) => d.name, by: (d) => d.name },
        { name: "Model", class: "wide muted about-cell", of: (d) => d.model },
        { name: "Health", of: healthOf, by: (d) => d.state },
        { name: "Temp", class: "number", falls: true, of: heatOf, by: (d) => d.temperature },
        { name: "Used", class: "number third", falls: true, of: (d) => (d.used === null ? "–" : `${d.used.toFixed(0)}%`), by: (d) => d.used },
        { name: "State", class: "muted fourth", of: (d) => (d.state === "asleep" ? "standby" : "online") },
        {
          name: "",
          class: "does",
          of: (d) => [
            h("button", { class: "tool", "aria-label": `SMART details of ${d.name}`, title: "SMART details", onclick: () => page.follow(`drive:${d.name}`) }, icon("info")),
            h("button", { class: "tool", "aria-label": `More for ${d.name}`, "aria-haspopup": "menu", title: "More", onclick: (event) => thingMenu(page, `drive:${d.name}`, event.currentTarget) }, icon("more")),
          ],
        },
      ],
    });
    return {
      update: () => table.show(listOf(page.feed, "drive"), emptyWords(page.feed.source("drives"), "There are no drives to show.")),
    };
  },
};
