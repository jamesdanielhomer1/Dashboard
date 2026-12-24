// Facts about the server. No settings.

import { h, setText } from "../../dom.js";
import { duration, join, memory, metric, moment } from "../../format.js";
import { summary, updatesOf } from "../../updates.js";

export default {
  title: () => "System",
  least: [250, 230, 600],
  metrics: () => [],

  create(body, _settings, page) {
    const { feed, server } = page;
    const { system } = server;
    const rows = {
      "Running since": () => {
        const at = feed.serverNow(performance.now());
        if (!system.started) return "";
        return at === null ? moment(system.started) : `${moment(system.started)}, ${duration(at - system.started)}`;
      },
      System: () => [system.os, `Linux ${system.kernel}`].filter(Boolean).join(", "),
      Processor: () => [system.processor, `${system.cores} threads`].filter(Boolean).join(", "),
      Memory: () => {
        const total = feed.source("memp").details?.total;
        const used = feed.value("memp");
        if (!total || used === null) return "";
        return `${memory((total * used) / 100).join(" ")} of ${memory(total).join(" ")} used`;
      },
      Address: () => location.hostname,
      Network: () => {
        if (feed.value("rx") === null) return "";
        const [into, out] = ["rx", "tx"].map((name) => join(metric(name, feed.value(name))));
        return `${into} in, ${out} out`;
      },
    };
    const cells = Object.keys(rows).map((name) => [h("dt", {}, name), h("dd")]);
    const [ready, fixes, restart] = [h("b"), h("small", { class: "bad" }), h("p", { class: "caution" })];
    const updates = h("button", { class: "button line", onclick: () => page.openUpdates() }, h("span", {}, ready, fixes), h("span", { class: "muted" }, "Updates"));
    body.append(h("h3", {}, system.hostname), updates, restart, h("dl", {}, cells.flat()));
    return {
      update() {
        const about = summary(updatesOf(feed));
        updates.hidden = !about;
        setText(ready, about?.text ?? "");
        setText(fixes, about?.fixes ?? "");
        setText(restart, about?.restart ?? "");
        restart.hidden = !about?.restart;
        Object.values(rows).forEach((words, i) => {
          const text = words();
          setText(cells[i][1], text);
          for (const cell of cells[i]) cell.hidden = !text;
        });
      },
    };
  },
};
