// Docker containers. No settings. A row that is selected shows in the Details and Logs tiles.

import { rowButtons } from "../../doing.js";
import { join, memory } from "../../format.js";
import { h } from "../../dom.js";
import { createTable, emptyWords } from "../../table.js";
import { addressOf, inOrder, launcherOf, listOf, newerImage, pageLink, wordOf } from "../../things.js";

/** The ports, and a link where a page answers behind one while the container runs. */
function ports({ pages, ports }) {
  const numbers = [...new Set([...pages.map((one) => one.port), ...ports.map((port) => port.outside)])].filter(Boolean);
  return numbers.flatMap((port, i) => {
    const one = pages.find((page) => page.port === port);
    const address = one && addressOf(one);
    return [i ? ", " : "", address ? pageLink(address, { title: `Open ${address}` }, String(port)) : h("span", { class: "muted" }, String(port))];
  });
}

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
        { name: "Name", class: "name", of: (c) => c.name, by: (c) => c.name },
        { name: "State", class: "third", of: (c) => wordOf(c.state), by: (c) => c.state },
        { name: "CPU", class: "number", falls: true, of: (c) => (c.cpu === null ? "–" : `${c.cpu.toFixed(1)}%`), by: (c) => c.cpu },
        { name: "RAM", class: "number fourth", falls: true, of: (c) => (c.memory === null ? "–" : join(memory(c.memory))), by: (c) => c.memory },
        { name: "Port", class: "number wide", of: ports },
        { name: "Update", class: "wide", of: (c) => (c.newer ? "available" : h("span", { class: "muted" }, c.newer === null ? "–" : "current")), by: (c) => Number(c.newer) },
        { name: "", class: "does", of: (c) => rowButtons(page, `container:${c.name}`, c.state) },
      ],
    });
    /** A row is drawn anew when its item changes, so the pages that answer are part of it. */
    const withPages = (c) => {
      const known = launcherOf(page.feed).list.find((item) => item.kind === "container" && item.of === c.name);
      return { ...c, newer: newerImage(page.feed, c), pages: ["running", "unhealthy"].includes(c.state) ? (known?.pages ?? []).map(({ port, host, path, secure, local }) => ({ port, host, path, secure, local })) : [] };
    };
    return {
      update: () => table.show(inOrder(listOf(page.feed, "container")).map(withPages), emptyWords(page.feed.source("containers"), "There are no containers on this server.")),
    };
  },
};
