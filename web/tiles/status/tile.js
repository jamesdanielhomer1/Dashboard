// One small box for each container or service. Setting: show.

import { h } from "../../dom.js";
import { emptyWords } from "../../table.js";
import { levelOf, listOf } from "../../things.js";

const KIND = { containers: "container", services: "service" };

export default {
  title: ({ show = "containers" }) => (show === "services" ? "State of services" : "State of containers"),
  least: [200, 120],
  metrics: ({ show = "containers" }) => [show],

  create(body, { show = "containers" }, page) {
    const list = h("ul", { class: "boxes" });
    const note = h("p", { class: "note", role: "status" });
    body.append(list, note);
    let shown = "";
    return {
      update() {
        const things = listOf(page.feed, KIND[show]).map(({ name, state }) => ({ name, state }));
        note.textContent = things.length ? "" : emptyWords(page.feed.source(show), "There is nothing to show.");
        const text = JSON.stringify([things, page.picked]);
        if (text === shown) return;
        shown = text;
        const focused = list.contains(document.activeElement) ? document.activeElement.dataset.of : null;
        const box = ({ name, state }) => {
          const of = `${KIND[show]}:${name}`;
          return h("li", {}, h("button", { class: "box state", "data-of": of, "data-level": levelOf(state), title: state, "aria-label": `${name}, ${state}`, "aria-pressed": String(page.picked === of), onclick: () => page.pick(of) }, h("span", {}, name)));
        };
        list.replaceChildren(...things.map(box));
        if (focused) [...list.querySelectorAll("button")].find((b) => b.dataset.of === focused)?.focus();
      },
    };
  },
};
