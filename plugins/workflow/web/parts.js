// Small parts that the tiles share.

import { h } from "/dom.js";
import { icon } from "./icons.js";

/** A button with an icon, words, or both. Without words it needs a `label`. */
export function button(words, picture, act, kind = "", label = null) {
  const square = words ? "" : "square";
  return h("button", { type: "button", class: `button ${square} ${kind}`, onclick: act, "aria-label": label, title: label }, picture ? icon(picture) : null, picture && words ? h("span", {}, words) : words || null);
}

/** Fills a line of tabs: [id, words, count]. */
export function tabs(el, list, chosen, pick) {
  const at = [...el.children].indexOf(document.activeElement);
  el.setAttribute("role", "tablist");
  el.replaceChildren(...list.map(([id, words, count]) => h("button", { role: "tab", "aria-selected": String(id === chosen), onclick: () => pick(id) }, words, count ? h("em", {}, String(count)) : null)));
  if (at >= 0) el.children[at]?.focus({ preventScroll: true });
}
