// Storage pools: ZFS, Btrfs and Linux RAID. No settings.

import { h } from "../../dom.js";
import { level, moment, storage } from "../../format.js";
import { listOf, stateOf } from "../../things.js";

/** The check that runs now, or the last one, in one line. */
export function checkWords({ doing, percent, at, found }) {
  if (doing) return `Running a ${doing}${percent === null ? "" : `, ${percent.toFixed(0)}% done`}`;
  const when = at ? `Last checked ${moment(at)}` : "";
  return [when, found].filter(Boolean).join(": ");
}

function row(pool, page) {
  const { name, kind, state, why, size, used, free, check } = pool;
  const parts = [
    h("div", {}, h("button", { class: "pick", "aria-pressed": String(page.picked === `pool:${name}`), onclick: () => page.pick(`pool:${name}`) }, name), h("span", { class: "muted" }, ` ${[kind, pool.level].filter(Boolean).join(" ")}`)),
    h("div", {}, stateOf(state)),
  ];
  if (why) parts.push(h("p", { class: "across bad" }, why));
  if (size) {
    const share = ((used ?? 0) / size) * 100;
    const fill = h("i");
    fill.style.width = `${Math.min(100, share)}%`;
    parts.push(h("div", { class: "meter thin", "data-level": level("disk", share) }, fill));
    parts.push(h("p", { class: "across muted" }, free === null ? storage(size).join(" ") : `${storage(free).join(" ")} free of ${storage(size).join(" ")}`));
  }
  const words = check && checkWords(check);
  if (words) parts.push(h("p", { class: "across muted" }, words));
  return h("li", {}, parts);
}

export default {
  title: () => "Pools",
  least: [270, 170, 460],
  metrics: () => ["pools"],

  create(body, _settings, page) {
    const list = h("ul", { class: "spaces" });
    body.append(list);
    let shown = "";
    return {
      update() {
        const pools = listOf(page.feed, "pool");
        const text = JSON.stringify([pools, page.picked]);
        if (text === shown) return;
        shown = text;
        const focused = list.contains(document.activeElement) ? document.activeElement.textContent : null;
        list.replaceChildren(...pools.map((pool) => row(pool, page)));
        if (focused) [...list.querySelectorAll("button")].find((b) => b.textContent === focused)?.focus();
      },
    };
  },
};
