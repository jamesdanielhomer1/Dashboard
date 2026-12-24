// The action log: who did what. No settings. People see their own lines, and root sees all.

import { api } from "../../api.js";
import { h } from "../../dom.js";
import { moment } from "../../format.js";
import { LOG_EVERY } from "../../settings.js";

function row(line) {
  const good = line.result === "ok";
  return h(
    "tr",
    {},
    h("td", { class: "muted" }, moment(line.at)),
    h("td", {}, line.user),
    h("td", {}, [line.action, line.target].filter(Boolean).join(" ")),
    h("td", { class: good ? "" : "bad" }, line.result),
    h("td", { class: "muted wide" }, line.address),
  );
}

export default {
  title: () => "Action log",
  least: [270, 200],
  metrics: () => [],

  create(body) {
    const rows = h("tbody");
    const heads = ["When", "Who", "What", "Result"].map((name) => h("th", {}, name));
    const table = h("table", {}, h("thead", {}, h("tr", {}, heads, h("th", { class: "wide" }, "From"))), rows);
    const note = h("p", { class: "note", role: "status" });
    body.append(h("div", { class: "scroll", tabindex: "0", role: "region", "aria-label": "Action log" }, table), note);
    let stopped = false;

    async function load() {
      if (document.hidden) return;
      try {
        const { lines } = await api("GET", "log");
        if (stopped) return;
        rows.replaceChildren(...lines.map(row));
        note.textContent = lines.length ? "" : "Nothing has been done yet.";
      } catch (error) {
        if (!stopped) note.textContent = `${error.message} ${error.hint}`;
      }
    }

    load();
    const timer = setInterval(load, LOG_EVERY);
    return {
      update() {},
      stop() {
        stopped = true;
        clearInterval(timer);
      },
    };
  },
};
