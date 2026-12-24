// The drives of the server and their health. No settings.

import { join, storage } from "../../format.js";
import { createTable, emptyWords } from "../../table.js";
import { listOf, stateOf } from "../../things.js";

export default {
  title: () => "Drives",
  least: [270, 170],
  metrics: () => ["drives"],

  create(body, _settings, page) {
    const table = createTable(body, page, {
      label: "Drives",
      kind: "drive",
      columns: [
        { name: "Name", of: (d) => d.name },
        { name: "Model", class: "wide muted", of: (d) => d.model },
        { name: "Health", of: (d) => stateOf(d.state) },
        { name: "Heat", class: "number", of: (d) => (d.temperature === null ? "–" : `${d.temperature}°C`) },
        { name: "Size", class: "number", of: (d) => (d.size ? join(storage(d.size)) : "–") },
      ],
    });
    return {
      update: () => table.show(listOf(page.feed, "drive"), emptyWords(page.feed.source("drives"), "There are no drives to show.")),
    };
  },
};
