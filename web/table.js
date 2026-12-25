// A table of things that keeps its rows while their numbers change, so the focus and the
// place in the list stay where they are.

import { thingMenu } from "./doing.js";
import { h } from "./dom.js";
import { dotOf, fits } from "./things.js";

/** Sorts by what `by` gives. Numbers and words both work, and what is unknown comes last. */
export function sorted(items, by, down) {
  const unknown = (value) => value === null || value === undefined || value === "";
  return items.toSorted((a, b) => {
    const [x, y] = [by(a), by(b)];
    if (unknown(x) || unknown(y)) return Number(unknown(x)) - Number(unknown(y));
    const order = typeof x === "number" && typeof y === "number" ? x - y : String(x).localeCompare(String(y), undefined, { numeric: true });
    return down ? -order : order;
  });
}

/**
 * columns: [{ name, class, of(item), by(item) }], where `of` gives text or elements. With `by`
 * the heading sorts. `falls` starts with the highest. `usual` is on the one that the tile sorts
 * by itself, from the highest.
 * kind: rows can be selected as things of this kind, and have a menu.
 * still: rows keep their places while the pointer is over them.
 * texts: gives what a typed word is looked for in; without it there is no filter.
 * Returns { show(items, empty) }.
 */
export function createTable(body, page, { label, columns, kind, texts, still }) {
  const rows = h("tbody");
  /** { i, down }, or null for the order that the tile gives. */
  let order = null;
  const heads = columns.map((column, i) => h("th", { class: column.class }, column.by ? h("button", { onclick: () => sort(i) }, column.name) : column.name));
  const words = `Filter ${label.toLowerCase()}`;
  const filter = texts && h("input", { class: "input filter", type: "search", placeholder: words, "aria-label": words, oninput: () => draw(true) });
  const note = h("p", { class: "note", role: "status" });
  const table = h("table", {}, h("thead", {}, h("tr", {}, heads)), rows);
  body.classList.add("has-table");
  body.append(...[filter, h("div", { class: "scroll", tabindex: "0", role: "region", "aria-label": label }, table), note].filter(Boolean));
  /** Name → { row, text }. */
  const shown = new Map();
  let last = [[], ""];

  /** One press sorts, the next turns it around, and the third gives the usual order again. */
  function sort(i) {
    const first = Boolean(columns[i].falls);
    if (order?.i !== i) order = { i, down: first };
    else order = order.down === first ? { i, down: !first } : null;
    nameHeads();
    draw(true);
  }

  /** Says at each heading whether the rows are in its order. */
  function nameHeads() {
    heads.forEach((head, i) => {
      const { by, name, usual } = columns[i];
      if (!by) return;
      const down = order ? order.down : true;
      const on = order ? order.i === i : usual;
      head.setAttribute("aria-sort", !on ? "none" : down ? "descending" : "ascending");
      head.firstChild.textContent = `${name}${!on ? "" : down ? " ↓" : " ↑"}`;
    });
  }
  nameHeads();

  function fill(row, item) {
    const at = [...row.querySelectorAll("a, button, input")].indexOf(document.activeElement);
    const of = kind && `${kind}:${item.name}`;
    const cells = columns.map((column, i) => {
      const content = column.of(item);
      const first = i === 0 && kind;
      return h("td", { class: column.class }, first ? h("div", { class: "named" }, dotOf(item.state), h("button", { class: "pick", onclick: () => page.pick(of) }, content)) : content);
    });
    row.replaceChildren(...cells);
    if (at >= 0) row.querySelectorAll("a, button, input")[at]?.focus({ preventScroll: true });
  }

  /** `asked` is whether the person just sorted or filtered. */
  function draw(asked = false) {
    const [items, empty] = last;
    const found = texts && filter.value ? items.filter((item) => fits(filter.value, ...texts(item))) : items;
    let list = order ? sorted(found, columns[order.i].by, order.down) : found;
    if (still && !asked && body.matches(":hover")) {
      const places = new Map([...shown.keys()].map((name) => [name, [...rows.children].indexOf(shown.get(name).row)]));
      list = list.toSorted((a, b) => (places.get(a.name) ?? Infinity) - (places.get(b.name) ?? Infinity) || 0);
    }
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
        const of = `${kind}:${item.name}`;
        if (kind) {
          row.classList.add("choice-row");
          row.addEventListener("click", (event) => event.target.closest("a, button, input") || page.pick(of));
          row.addEventListener("contextmenu", (event) => {
            if (event.target.closest("a")) return;
            event.preventDefault();
            const box = row.getBoundingClientRect();
            thingMenu(page, of, { x: event.clientX || box.left + 20, y: event.clientY || box.bottom });
          });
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
      if (rows.children[i] === one.row) return;
      // A row that moves loses the focus, so it is given back.
      const focused = one.row.contains(document.activeElement) ? document.activeElement : null;
      rows.insertBefore(one.row, rows.children[i] ?? null);
      focused?.focus({ preventScroll: true });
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
