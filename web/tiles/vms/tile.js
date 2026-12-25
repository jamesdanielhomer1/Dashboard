// Virtual machines of libvirt. No settings. A row that is selected shows in the Details tile.

import { rowButtons } from "../../doing.js";
import { join, memory } from "../../format.js";
import { h } from "../../dom.js";
import { createTable, emptyWords } from "../../table.js";
import { inOrder, listOf, wordOf } from "../../things.js";

/** Numbers as text that sorts by each of its parts. */
const inNumbers = (address) => address && address.split(".").map((part) => part.padStart(3, "0")).join(".");

export default {
  title: () => "Virtual machines",
  least: [290, 170],
  metrics: () => ["vms"],

  create(body, _settings, page) {
    const table = createTable(body, page, {
      label: "Virtual machines",
      kind: "vm",
      columns: [
        { name: "VM", class: "name", of: (v) => v.name, by: (v) => v.name },
        { name: "State", class: "fourth", of: (v) => wordOf(v.state), by: (v) => v.state },
        { name: "CPU", class: "number", falls: true, of: (v) => (v.cpu === null ? "–" : `${v.cpu.toFixed(1)}%`), by: (v) => v.cpu },
        { name: "RAM", class: "number third", falls: true, of: (v) => (v.memory === null ? "–" : join(memory(v.memory))), by: (v) => v.memory },
        { name: "IP", class: "wide", of: (v) => v.address ?? h("span", { class: "muted" }, "none"), by: (v) => inNumbers(v.address) },
        { name: "", class: "does", of: (v) => rowButtons(page, `vm:${v.name}`, v.state) },
      ],
    });
    return {
      update: () => table.show(inOrder(listOf(page.feed, "vm")), emptyWords(page.feed.source("vms"), "There are no virtual machines on this server.")),
    };
  },
};
