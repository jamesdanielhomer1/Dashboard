// The services of systemd. No settings. What failed comes first.

import { rowButtons } from "../../doing.js";
import { h } from "../../dom.js";
import { createTable, emptyWords } from "../../table.js";
import { inOrder, listOf, wordOf } from "../../things.js";

/** Whether it starts with the server. The switch moves when the server says that it changed. */
function bootSwitch(page, { name, boot }) {
  const on = boot.startsWith("enabled");
  const able = boot === "enabled" || boot === "disabled";
  const flip = (event) => {
    event.preventDefault();
    page.act(`service:${name}`, on ? "service.disable" : "service.enable");
  };
  return h("input", { type: "checkbox", class: "switch", role: "switch", checked: on, disabled: !able, "aria-label": `Start ${name} at boot`, title: able ? null : "Something else decides when it starts", onclick: flip });
}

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
        { name: "Unit", class: "name", of: (s) => s.name, by: (s) => s.name },
        { name: "About", class: "wide muted about-cell", of: (s) => s.about },
        { name: "State", of: (s) => wordOf(s.state), by: (s) => s.state },
        { name: "At boot", class: "third", of: (s) => bootSwitch(page, s) },
        { name: "", class: "does", of: (s) => rowButtons(page, `service:${s.name}`, s.state) },
      ],
    });
    return {
      update: () => table.show(inOrder(listOf(page.feed, "service")), emptyWords(page.feed.source("services"), "There are no services to show.")),
    };
  },
};
