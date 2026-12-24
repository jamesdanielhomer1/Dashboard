// A table of things that keeps its rows while their numbers change, so the focus and the
// place in the list stay where they are.

import { h } from "./dom.js";
import { fits } from "./things.js";

/**
 * columns: [{ name, class, of(item) }], where `of` gives text or elements.
 * kind: rows can be selected as things of this kind.
 * texts: gives what a typed word is looked for in; without it there is no filter.
 * Returns { show(items, empty) }.
 */
export function createTable(body, page, { label, columns, kind, texts }) {
  const rows = h("tbody");
  const heads = columns.map((column) => h("th", { class: column.class }, column.name));
  const filter = texts && h("input", { class: "input filter", type: "search", placeholder: "Filter", "aria-label": `Filter ${label.toLowerCase()}`, oninput: () => draw() });
  const note = h("p", { class: "note", role: "status" });
  const table = h("table", {}, h("thead", {}, h("tr", {}, heads)), rows);
  body.append(...[filter, h("div", { class: "scroll", tabindex: "0", role: "region", "aria-label": label }, table), note].filter(Boolean));
  /** Name → { row, text }. */
  const shown = new Map();
  let last = [[], ""];

  function fill(row, item) {
    const focused = row.contains(document.activeElement);
    const of = kind && `${kind}:${item.name}`;
    const cells = columns.map((column, i) => {
      const content = column.of(item);
      const first = i === 0 && kind;
      return h("td", { class: column.class }, first ? h("button", { class: "pick", onclick: () => page.pick(of) }, content) : content);
    });
    row.replaceChildren(...cells);
    if (focused) row.querySelector("button")?.focus({ preventScroll: true });
  }

  function draw() {
    const [items, empty] = last;
    const list = texts && filter.value ? items.filter((item) => fits(filter.value, ...texts(item))) : items;
    const names = new Set(list.map((item) => item.name));
    for (const [name, { row }] of shown) {
      if (names.has(name)) continue;
      row.remove();
      shown.delete(name);
    }
    list.forEach((item, i) => {
      const text = JSON.stringify(item);
      let one = shown.get(item.name);
      if (!one) {
        const row = h("tr", {});
        if (kind) {
          row.classList.add("choice-row");
          row.addEventListener("click", (event) => event.target.closest("a, button") || page.pick(`${kind}:${item.name}`));
        }
        one = { row, text: "" };
        shown.set(item.name, one);
      }
      if (one.text !== text) {
        one.text = text;
        fill(one.row, item);
      }
      const picked = kind && page.picked === `${kind}:${item.name}`;
      one.row.classList.toggle("picked", Boolean(picked));
      if (kind) one.row.querySelector(".pick").setAttribute("aria-pressed", String(Boolean(picked)));
      if (rows.children[i] !== one.row) rows.insertBefore(one.row, rows.children[i] ?? null);
    });
    table.hidden = list.length === 0;
    note.textContent = list.length ? "" : items.length ? "Nothing fits the filter." : empty;
  }

  return {
    show(items, empty) {
      last = [items, empty];
      draw();
    },
  };
}

/** What to say in place of an empty table, by the state of its source. */
export const emptyWords = (source, words) => (source.state === "starting" ? "The first look is on its way." : source.details ? words : "");
