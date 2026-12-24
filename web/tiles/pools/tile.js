// Storage pools: ZFS, Btrfs and Linux RAID. No settings.

import { quickButton } from "../../doing.js";
import { h } from "../../dom.js";
import { share } from "../../facts.js";
import { duration } from "../../format.js";
import { dotOf, listOf, spaceOf, wordOf } from "../../things.js";

/** The check that runs now, or the last one, in one line. */
export function checkWords({ doing, paused, rebuilt, percent, at, found }, now = Date.now()) {
  if (doing) {
    const name = { check: paused ? "Scrub paused" : "Scrubbing", repair: "Repairing", rebuild: "Rebuilding" }[doing];
    // The rest takes as long as the start did, more or less.
    const left = !paused && percent > 1 && at && now > at ? `about ${duration(((now - at) / percent) * (100 - percent))} left` : "";
    return [name, percent !== null && `${percent.toFixed(0)}%`, left].filter(Boolean).join(", ");
  }
  return [at && `Last ${rebuilt ? "rebuild" : "scrub"} ${duration(now - at)} ago`, found].filter(Boolean).join(", ");
}

/** The buttons for a check of all data: a word to start one, and pictures while it runs. */
function buttonsOf({ name, can }, page) {
  const of = `pool:${name}`;
  const words = { pause: "Pause scrub", resume: "Resume scrub", cancel: "Cancel scrub" };
  if (can.includes("scrub") && !can.includes("resume")) return h("button", { class: "button", "data-doing": `pool.scrub ${name}`, "aria-label": `Scrub ${name}`, onclick: () => page.act(of, "pool.scrub") }, "Scrub");
  return can.filter((verb) => words[verb]).map((verb) => quickButton(page, of, `pool.${verb}`, words[verb]));
}

function row(pool, page, now) {
  const { name, kind, state, why, size, used, free, check } = pool;
  const words = check && checkWords(check, now);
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
      h("span", { class: "buttons" }, buttonsOf(pool, page)),
    ),
    why && h("p", { class: "bad" }, why),
    size ? spaceOf(used, free, size) : null,
    check?.doing && check.percent !== null ? share(check.percent) : null,
    words && h("p", { class: check.doing ? "" : "muted" }, words),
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
        const now = page.feed.serverNow(performance.now()) ?? Date.now();
        const text = JSON.stringify([pools, page.picked, Math.floor(now / 60_000)]);
        if (text === shown) return;
        shown = text;
        const focused = list.contains(document.activeElement) ? [...list.querySelectorAll("button")].indexOf(document.activeElement) : -1;
        list.replaceChildren(...pools.map((pool) => row(pool, page, now)));
        if (focused >= 0) list.querySelectorAll("button")[focused]?.focus();
      },
    };
  },
};
