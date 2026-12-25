// Names and values under each other, with bars between them, as the small hardware tiles show.

import { h } from "./dom.js";

/** [[name, value]] as a list. */
export const facts = (pairs) => h("dl", {}, pairs.flatMap(([name, value]) => [h("dt", {}, name), h("dd", {}, value)]));

/** A bar for a share in percent. Empty while it is not known. */
export function share(percent, level = "ok") {
  const fill = h("i");
  fill.style.width = `${Math.max(0, Math.min(100, percent ?? 0))}%`;
  return h("div", { class: "meter thin", "data-level": level }, fill);
}
