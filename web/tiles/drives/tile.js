// The drives of the server and their health. No settings.

import { h, icon } from "../../dom.js";
import { join, storage } from "../../format.js";
import { createTable, emptyWords } from "../../table.js";
import { listOf, wordOf } from "../../things.js";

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
        { name: "Health", of: (d) => wordOf(d.state) },
        { name: "Temp", class: "number", falls: true, of: (d) => (d.temperature === null ? "–" : `${d.temperature}°C`), by: (d) => d.temperature },
        { name: "Size", class: "number third", falls: true, of: (d) => (d.size ? join(storage(d.size)) : "–"), by: (d) => d.size },
        { name: "", class: "does", of: (d) => h("button", { class: "tool", "aria-label": `Details of ${d.name}`, title: "Details", onclick: () => page.follow(`drive:${d.name}`) }, icon("info")) },
      ],
    });
    return {
      update: () => table.show(listOf(page.feed, "drive"), emptyWords(page.feed.source("drives"), "There are no drives to show.")),
    };
  },
};
