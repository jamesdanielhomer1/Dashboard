// A menu that opens beside a button or where the pointer is.

import { h, icon } from "./dom.js";

let closeOpen = () => {};

/**
 * `at` is an element to open below, or { x, y }. `items` holds { name, icon, about, key, run,
 * danger, disabled, on }, or null for a line between groups. `head` is shown above them.
 */
export function openMenu(at, items, { name = "Menu", head = null, wide = false } = {}) {
  closeOpen();
  const back = document.activeElement;
  const buttons = items.map((item) =>
    item
      ? h(
          "button",
          { role: item.on === undefined ? "menuitem" : "menuitemradio", "aria-checked": item.on === undefined ? null : String(item.on), class: item.danger ? "danger" : "", disabled: item.disabled, tabindex: "-1", onclick: () => (close(), item.run()) },
          icon(item.icon),
          h("span", {}, item.name, item.about && h("small", {}, item.about)),
          item.on && icon("check"),
          item.key && h("kbd", {}, item.key),
        )
      : h("hr"),
  );
  const menu = h("div", { class: `pop ${wide ? "wide" : ""}`, role: "menu", "aria-label": name }, head && h("div", { class: "pop-head" }, head), buttons);
  document.body.append(menu);

  const spot = at instanceof Element ? at.getBoundingClientRect() : { left: at.x, bottom: at.y - 5, top: at.y + 5 };
  const { width, height } = menu.getBoundingClientRect();
  const below = spot.bottom + 5;
  menu.style.left = `${Math.max(8, Math.min(spot.left, innerWidth - width - 8))}px`;
  menu.style.top = `${below + height > innerHeight - 8 ? Math.max(8, spot.top - 5 - height) : below}px`;

  function close() {
    if (closeOpen !== close) return;
    closeOpen = () => {};
    removeEventListener("pointerdown", outside, true);
    removeEventListener("blur", close);
    const inside = menu.contains(document.activeElement);
    menu.remove();
    if (inside && back?.isConnected) back.focus({ preventScroll: true });
  }
  function outside(event) {
    if (menu.contains(event.target)) return;
    close();
    // The button that opened it only closes it again.
    if (at instanceof Element && at.contains(event.target)) {
      addEventListener("click", swallow, { capture: true, once: true });
      addEventListener("pointerup", () => setTimeout(() => removeEventListener("click", swallow, true)), { once: true });
      addEventListener("pointercancel", () => removeEventListener("click", swallow, true), { once: true });
    }
  }
  const swallow = (event) => event.stopPropagation();
  menu.addEventListener("keydown", (event) => {
    event.stopPropagation();
    const able = [...menu.querySelectorAll("button:not(:disabled)")];
    const now = able.indexOf(document.activeElement);
    const to = { ArrowDown: now + 1, ArrowUp: now - 1, Home: 0, End: -1 }[event.key];
    if (to !== undefined) {
      event.preventDefault();
      able.at(to % able.length)?.focus();
    } else if (event.key === "Escape" || event.key === "Tab") {
      event.preventDefault();
      close();
    }
  });
  menu.addEventListener("contextmenu", (event) => event.preventDefault());
  addEventListener("pointerdown", outside, true);
  addEventListener("blur", close);
  closeOpen = close;
  menu.querySelector("button:not(:disabled)")?.focus({ preventScroll: true });
}

export const closeMenu = () => closeOpen();
