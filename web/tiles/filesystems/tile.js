// Every local file system with its space. No settings.

import { h } from "../../dom.js";
import { level, storage } from "../../format.js";

function row({ path, kind, used, free }) {
  const share = used + free ? (used / (used + free)) * 100 : 0;
  const fill = h("i");
  fill.style.width = `${share}%`;
  return h(
    "li",
    {},
    h("div", {}, h("b", {}, path), h("span", { class: "muted" }, ` ${kind}`)),
    h("div", { class: "muted" }, `${storage(free).join(" ")} free of ${storage(used + free).join(" ")}`),
    h("div", { class: "meter thin", "data-level": level("disk", share) }, fill),
  );
}

export default {
  title: () => "File systems",
  least: [270, 170, 460],
  metrics: () => ["disk"],

  create(body, _settings, { feed }) {
    const list = h("ul", { class: "spaces" });
    body.append(list);
    let shown = "";
    return {
      update() {
        const spaces = feed.source("disk").details?.list ?? [];
        const text = JSON.stringify(spaces);
        if (text === shown) return;
        shown = text;
        list.replaceChildren(...spaces.map(row));
      },
    };
  },
};
