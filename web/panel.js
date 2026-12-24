// The panel at the right of the page: style, security, plugins and commands. One at a time, and
// the page stays usable beside it.

import { h, icon } from "./dom.js";

let host = null;
/** The panel that is open: { title, close }. */
let open = null;

/** Says where panels go. */
export function panelsIn(el) {
  host = el;
  open = null;
}

/** Whether the panel with this title is open. */
export const isOpen = (title) => open?.title === title;

/** Closes what is open. Says whether there was something. */
export function closePanel() {
  if (!open) return false;
  open.close();
  return true;
}

/**
 * Opens a panel in place of the one that is there. `fill(close)` returns what is in it.
 * Returns { panel, close }, where `panel` gets a "close" event at the end. Opening a panel that is open closes it: then
 * it returns null.
 */
export function openPanel(title, fill) {
  const again = open?.title === title;
  const back = open?.back ?? document.activeElement;
  closePanel();
  if (again) return null;
  const panel = h("div", { class: "inside" });
  const me = { title, back, close };
  function close() {
    if (open !== me) return;
    open = null;
    const inside = host.contains(document.activeElement);
    host.hidden = true;
    host.replaceChildren();
    panel.dispatchEvent(new Event("close"));
    if (inside && back?.isConnected) back.focus({ preventScroll: true });
  }
  open = me;
  panel.append(...[fill(close)].flat());
  host.replaceChildren(h("header", {}, h("h2", {}, title), h("button", { class: "button square", "aria-label": "Close", title: "Close (Esc)", onclick: close }, icon("close"))), panel);
  host.setAttribute("aria-label", title);
  host.hidden = false;
  (panel.querySelector("[autofocus]") ?? host.querySelector("button")).focus({ preventScroll: true });
  return { panel, close };
}
