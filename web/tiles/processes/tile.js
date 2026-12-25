// What runs on this server, process by process. No settings.

import { quickButton } from "../../doing.js";
import { join, memory } from "../../format.js";
import { createTable, emptyWords } from "../../table.js";

export default {
  title: () => "Processes",
  least: [270, 200],
  metrics: () => ["processes"],

  create(body, _settings, page) {
    const table = createTable(body, page, {
      label: "Processes",
      texts: (p) => [p.command, p.user, String(p.pid)],
      // Rows that change places while someone reaches for a button are dangerous.
      still: true,
      columns: [
        { name: "PID", class: "number third muted", of: (p) => String(p.pid), by: (p) => p.pid },
        { name: "Command", class: "name", of: (p) => p.command, by: (p) => p.command },
        { name: "User", class: "fourth muted", of: (p) => p.user, by: (p) => p.user },
        { name: "CPU", class: "number", falls: true, usual: true, of: (p) => (p.cpu === null ? "–" : `${p.cpu.toFixed(1)}%`), by: (p) => p.cpu },
        { name: "RAM", class: "number fourth", falls: true, of: (p) => join(memory(p.memory)), by: (p) => p.memory },
        { name: "", class: "does", of: (p) => quickButton(page, `process:${p.name}`, "process.kill", "Kill") },
      ],
    });
    return {
      update() {
        const source = page.feed.source("processes");
        table.show(source.details ?? [], emptyWords(source, "There is nothing to show."));
      },
    };
  },
};
