// Storage pools: ZFS, Btrfs and Linux RAID. No settings.

import { h } from "../../dom.js";
import { moment } from "../../format.js";
import { dotOf, listOf, spaceOf, wordOf } from "../../things.js";

/** The check that runs now, or the last one, in one line. */
export function checkWords({ doing, percent, at, found }) {
  if (doing) return `Running a ${doing}${percent === null ? "" : `, ${percent.toFixed(0)}% done`}`;
  const when = at ? `Last checked ${moment(at)}` : "";
  return [when, found].filter(Boolean).join(": ");
}

function row(pool, page) {
  const { name, kind, state, why, size, used, free, check } = pool;
  const words = check && checkWords(check);
  return h(
    "li",
    {},
    h(
      "header",
      {},
      dotOf(state),
      h("button", { class: "pick", "aria-pressed": String(page.picked === `pool:${name}`), onclick: () => page.pick(`pool:${name}`) }, name),
      h("span", { class: "muted" }, [kind, pool.level].filter(Boolean).join(" ")),
      wordOf(state),
    ),
    why && h("p", { class: "bad" }, why),
    size ? spaceOf(used ?? 0, free, size) : null,
    words && h("p", { class: "muted" }, words),
  );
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
