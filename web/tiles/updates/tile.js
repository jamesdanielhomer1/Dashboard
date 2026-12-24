// Packages that can be updated. No settings. A click opens the window that explains them.

import { h } from "../../dom.js";
import { createTable, emptyWords } from "../../table.js";
import { summary, tagOf, updatesOf } from "../../updates.js";

export default {
  title: () => "Updates",
  least: [270, 170],
  metrics: () => ["updates"],

  create(body, _settings, page) {
    const restart = h("p", { class: "caution" });
    body.append(restart);
    const table = createTable(body, page, {
      label: "Updates",
      texts: (one) => [one.name, one.title],
      columns: [
        { name: "Package", of: (one) => h("button", { class: "pick", onclick: () => page.openUpdates(one.name) }, one.name) },
        { name: "What it is", class: "wide muted", of: (one) => one.title },
        { name: "New version", class: "wide", of: (one) => one.new },
        { name: "", class: "number", of: tagOf },
      ],
    });
    return {
      update() {
        const details = updatesOf(page.feed);
        const words = summary(details)?.restart ?? "";
        restart.textContent = words;
        restart.hidden = !words;
        table.show(details?.packages ?? [], emptyWords(page.feed.source("updates"), "Everything is up to date."));
      },
    };
  },
};
