// The timers of systemd: work that starts at set times. No settings.

import { duration } from "../../format.js";
import { act } from "../../doing.js";
import { h, icon } from "../../dom.js";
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
        { name: "Timer", class: "name", of: (t) => t.name, by: (t) => t.name },
        { name: "Schedule", class: "third muted about-cell", of: (t) => t.schedule.join(", ") },
        { name: "Next", class: "number", of: (t) => t.next && (t.in ? `in ${t.in}` : "now"), by: (t) => t.next },
        { name: "Last", class: "number fourth muted", of: (t) => (t.last ? `${t.ago} ago` : "never"), by: (t) => t.last },
        { name: "", class: "does", of: (t) => h("button", { class: "tool starts", "aria-label": `Run ${t.name} now`, title: "Run now", onclick: () => act({ op: "timer.run", target: t.name, label: "Run now" }) }, icon("play")) },
      ],
    });
    return {
      update() {
        const at = now();
        const timers = timersOf(page.feed).map((t) => ({ ...t, in: t.next > at ? duration(t.next - at) : "", ago: t.last ? duration(at - t.last) : "" }));
        table.show(timers.toSorted((a, b) => (a.next ?? Infinity) - (b.next ?? Infinity)), emptyWords(page.feed.source("services"), "There are no timers on this server."));
      },
    };
  },
};
