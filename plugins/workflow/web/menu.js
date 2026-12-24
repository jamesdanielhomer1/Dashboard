// A menu at a point of the page. Items are { label, about, icon, kind, key, act, danger }, or
// null for a line between them.

import { h } from "/dom.js";

let shown = null;

export function closeMenu() {
  const { el, back } = shown ?? {};
  shown = null;
  el?.remove();
  if (el && document.activeElement === document.body) back?.focus?.({ preventScroll: true });
}

export function openMenu(x, y, label, items) {
  closeMenu();
  const back = document.activeElement;
  const el = h("div", { class: "menu-box", role: "menu", "aria-label": label }, items.map((item) => {
    if (!item) return h("hr");
    const act = () => (closeMenu(), item.act());
    const text = h("span", {}, item.label, item.about && h("small", {}, item.about));
    const mark = item.icon && h("span", { class: `mark ${item.kind ?? ""}` }, item.icon);
    return h("button", { role: "menuitem", class: item.danger ? "danger" : "", onclick: act }, mark, text, item.key && h("kbd", {}, item.key));
  }));
  document.body.append(el);
  shown = { el, back };
  el.style.left = `${Math.max(8, Math.min(x, innerWidth - el.offsetWidth - 8))}px`;
  el.style.top = `${Math.max(8, Math.min(y, innerHeight - el.offsetHeight - 8))}px`;
  el.addEventListener("keydown", (event) => {
    const buttons = [...el.querySelectorAll("button")];
    const at = buttons.indexOf(document.activeElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: -1 }[event.key];
    if (to !== undefined) buttons.at(to % buttons.length).focus();
    else if (event.key === "Escape") closeMenu();
    else return;
    event.preventDefault();
    event.stopPropagation();
  });
  el.querySelector("button")?.focus({ preventScroll: true });
}

/** The same, below a button. */
export function menuBelow(button, label, items) {
  const { left, bottom } = button.getBoundingClientRect();
  openMenu(left, bottom + 4, label, items);
}

addEventListener("pointerdown", (event) => shown && !shown.el.contains(event.target) && closeMenu(), true);
addEventListener("blur", closeMenu);
