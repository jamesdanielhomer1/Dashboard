// Docker containers. No settings. A row that is selected shows in the Details and Logs tiles.

import { join, memory } from "../../format.js";
import { createTable, emptyWords } from "../../table.js";
import { inOrder, listOf, stateOf } from "../../things.js";

const portsOf = ({ ports }) => [...new Set(ports.map((port) => port.outside))].join(", ");

export default {
  title: () => "Containers",
  least: [270, 200],
  metrics: () => ["containers"],

  create(body, _settings, page) {
    const table = createTable(body, page, {
      label: "Containers",
      kind: "container",
      texts: (c) => [c.name, c.about, c.image, c.project, c.state],
      columns: [
        { name: "Name", of: (c) => c.name },
        { name: "State", of: (c) => stateOf(c.state) },
        { name: "Processor", class: "number", of: (c) => (c.cpu === null ? "–" : `${c.cpu.toFixed(1)}%`) },
        { name: "Memory", class: "number wide", of: (c) => (c.memory === null ? "–" : join(memory(c.memory))) },
        { name: "Ports", class: "number wide", of: portsOf },
      ],
    });
    return {
      update: () => table.show(inOrder(listOf(page.feed, "container")), emptyWords(page.feed.source("containers"), "There are no containers on this server.")),
    };
  },
};
