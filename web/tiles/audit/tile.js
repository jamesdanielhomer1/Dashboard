// The action log: who did what. No settings. People see their own lines, and root can see all.

import { api } from "../../api.js";
import { h } from "../../dom.js";
import { moment } from "../../format.js";
import { LOG_EVERY } from "../../settings.js";
import { fits } from "../../things.js";

function row(line, all) {
  const good = ["ok", "started", "closed"].includes(line.result);
  return h(
    "tr",
    { title: line.address ? `From ${line.address}` : null },
    h("td", { class: "muted number when" }, moment(line.at)),
    all && h("td", {}, line.user),
    h("td", { class: "name" }, line.action, " ", h("span", { class: "muted" }, line.target)),
    h("td", { class: `does ${good ? "" : "bad"}` }, line.result),
  );
}

export default {
  title: () => "Action log",
  least: [270, 200],
  metrics: () => [],

  create(body, _settings, { server }) {
    const rows = h("tbody");
    const table = h("table", {}, rows);
    let lines = [];
    const who = h("select", { "aria-label": "Whose actions", onchange: () => draw() }, h("option", { value: "me" }, "My actions"), server.user === "root" && h("option", { value: "all" }, "Everyone"));
    const word = h("input", { class: "input filter", type: "search", placeholder: "Filter", "aria-label": "Filter the action log", oninput: () => draw() });
    const note = h("p", { class: "note", role: "status" });
    body.append(h("div", { class: "bar" }, who, word), h("div", { class: "scroll", tabindex: "0", role: "region", "aria-label": "Action log" }, table), note);
    let stopped = false;

    function draw() {
      const all = who.value === "all";
      const some = lines.filter((line) => (all || line.user === server.user) && fits(word.value, line.action, line.target, line.user, line.result));
      rows.replaceChildren(...some.map((line) => row(line, all)));
      note.textContent = some.length ? "" : word.value ? "Nothing fits the filter." : "Nothing has been done yet.";
    }

    async function load() {
      if (document.hidden) return;
      try {
        const answer = await api("GET", "log");
        if (stopped) return;
        ({ lines } = answer);
        draw();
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
