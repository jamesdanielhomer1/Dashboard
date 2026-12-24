// Every local file system with its space. No settings.

import { h } from "../../dom.js";
import { dotOf, spaceOf } from "../../things.js";

function row({ path, kind, used, free }) {
  return h("li", {}, h("header", {}, dotOf("running"), h("b", {}, path), h("span", { class: "muted" }, kind)), spaceOf(used, free));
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
