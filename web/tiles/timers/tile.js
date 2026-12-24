// The timers of systemd: work that starts at set times. No settings.

import { duration, moment } from "../../format.js";
import { act } from "../../doing.js";
import { h } from "../../dom.js";
import { createTable, emptyWords } from "../../table.js";
import { timersOf } from "../../things.js";

export default {
  title: () => "Timers",
  least: [270, 200],
  metrics: () => ["services"],

  create(body, _settings, page) {
    const now = () => page.feed.serverNow(performance.now()) ?? Date.now();
    const table = createTable(body, page, {
      label: "Timers",
      texts: (t) => [t.name, t.about, t.starts],
      columns: [
        { name: "Name", of: (t) => t.name },
        { name: "When", class: "wide muted", of: (t) => t.schedule.join(", ") },
        { name: "Next", of: (t) => t.next && (t.in ? `in ${t.in}` : "now") },
        { name: "Last", class: "wide muted", of: (t) => (t.last ? moment(t.last) : "never") },
        { name: "", class: "number", of: (t) => h("button", { class: "button small", "aria-label": `Run ${t.name} now`, onclick: () => act({ op: "timer.run", target: t.name, label: "Run now" }) }, "Run now") },
      ],
    });
    return {
      update() {
        const at = now();
        const timers = timersOf(page.feed).map((t) => ({ ...t, in: t.next > at ? duration(t.next - at) : "" }));
        table.show(timers.toSorted((a, b) => (a.next ?? Infinity) - (b.next ?? Infinity)), emptyWords(page.feed.source("services"), "There are no timers on this server."));
      },
    };
  },
};
