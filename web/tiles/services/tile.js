// The services of systemd. No settings. What failed comes first.

import { createTable, emptyWords } from "../../table.js";
import { inOrder, listOf, stateOf } from "../../things.js";

export default {
  title: () => "Services",
  least: [270, 200],
  metrics: () => ["services"],

  create(body, _settings, page) {
    const table = createTable(body, page, {
      label: "Services",
      kind: "service",
      texts: (s) => [s.name, s.about, s.state],
      columns: [
        { name: "Name", of: (s) => s.name },
        { name: "What it is", class: "wide muted", of: (s) => s.about },
        { name: "State", of: (s) => stateOf(s.state) },
        { name: "With the server", class: "wide muted", of: (s) => (s.boot.startsWith("enabled") ? "starts" : s.boot === "disabled" ? "does not start" : "") },
      ],
    });
    return {
      update: () => table.show(inOrder(listOf(page.feed, "service")), emptyWords(page.feed.source("services"), "There are no services to show.")),
    };
  },
};
