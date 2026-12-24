// When containers or services ran, stopped or failed. Settings: show, history.

import { api } from "../../api.js";
import { cursor } from "../../cursor.js";
import { h, setText } from "../../dom.js";
import { clock, moment } from "../../format.js";
import { HISTORY } from "../../settings.js";
import { emptyWords } from "../../table.js";
import { levelOf, listOf } from "../../things.js";
import { worthShowing } from "./states.js";

const KIND = { containers: "container", services: "service" };
/** The page adds what changes by itself. This fills in what it missed. */
const ASK_EVERY = 300_000;
const DRAW_EVERY = 10_000;
/** A server can have hundreds of services. Those that changed come first. */
const MOST = 60;

export default {
  title: ({ show = "containers" }) => (show === "services" ? "When services ran" : "When containers ran"),
  least: [270, 170],
  metrics: ({ show = "containers" }) => [show],

  create(body, { show = "containers", history = "24 hours" }, page) {
    const { feed } = page;
    let length = HISTORY[history];
    /** Name → changes, as [time, state]. Null before the first answer. */
    let known = null;
    let asked = -Infinity;
    let drawn = -Infinity;
    let stopped = false;
    let problem = "";

    const keys = [["ok", "running"], ["warning", "paused"], ["off", "stopped"], ["critical", "failed"]];
    const legend = h("div", { class: "legend" }, keys.map(([level, words]) => h("span", {}, h("i", { class: "state-key", "data-level": level }), words)));
    const when = h("div", { class: "legend", hidden: true });
    const choice = h("select", { "aria-label": "Length of history", onchange: () => choose(choice.value) }, Object.keys(HISTORY).map((name) => h("option", { selected: HISTORY[name] === length }, name)));
    const rows = h("div", { class: "lanes scroll", tabindex: "0", role: "region", "aria-label": "States over time" });
    const note = h("p", { class: "note", role: "status" });
    body.append(h("div", { class: "bar" }, legend, when, choice), rows, note);

    const end = () => feed.serverNow(performance.now()) ?? Date.now();

    function choose(name) {
      length = HISTORY[name];
      asked = drawn = -Infinity;
      tile.update();
    }

    rows.addEventListener("pointermove", (event) => {
      const lane = event.target.closest(".lane");
      if (!lane) return cursor.point(null);
      const box = lane.getBoundingClientRect();
      const to = end();
      cursor.point(to - length + Math.max(0, Math.min(1, (event.clientX - box.left) / box.width)) * length);
    });
    rows.addEventListener("pointerleave", () => cursor.point(null));
    const unfollow = cursor.follow(mark);

    async function load() {
      asked = performance.now();
      const wanted = length;
      try {
        const { things } = await api("GET", `states?of=${show}&from=${Math.floor(end() - wanted)}`);
        if (stopped || wanted !== length) return;
        known = new Map(things.map(({ name, changes }) => [name, changes]));
        problem = "";
      } catch (error) {
        if (stopped || wanted !== length) return;
        problem = `${error.message} ${error.hint ?? ""}`;
      }
      drawn = -Infinity;
      tile.update();
    }

    /** Adds what the page sees change. True if something did. */
    function follow() {
      const source = feed.source(show);
      if (!known || source.state !== "ok") return false;
      const now = new Map(listOf(feed, KIND[show]).map(({ name, state }) => [name, state]));
      let changed = false;
      for (const name of new Set([...known.keys(), ...now.keys()])) {
        const changes = known.get(name) ?? [];
        const state = now.get(name) ?? "";
        if ((changes.at(-1)?.[1] ?? "") === state) continue;
        known.set(name, [...changes, [end(), state]]);
        changed = true;
      }
      return changed;
    }

    /** The line at the time that is pointed at, in this tile or another one. */
    function mark() {
      const from = end() - length;
      const share = cursor.at === null ? -1 : (cursor.at - from) / length;
      const on = share >= 0 && share <= 1;
      legend.hidden = on;
      when.hidden = !on;
      if (on) setText(when, length > HISTORY["24 hours"] ? moment(cursor.at) : clock(cursor.at, true));
      for (const line of rows.querySelectorAll("u")) {
        line.hidden = !on;
        line.style.left = `${share * 100}%`;
      }
    }

    function draw() {
      drawn = performance.now();
      const to = end();
      const from = to - length;
      const things = worthShowing([...(known ?? [])].map(([name, changes]) => ({ name, changes })), from, to);
      const lane = ({ name, pieces }) => {
        const parts = pieces.map((piece) => {
          const words = `${name}: ${piece.state} from ${moment(piece.from)}`;
          const el = h("i", { title: words, "data-level": levelOf(piece.state) });
          const left = Math.max(0, (piece.from - from) / length) * 100;
          el.style.left = `${left}%`;
          el.style.width = `max(2px, ${((piece.to - from) / length) * 100 - left}%)`;
          return el;
        });
        const last = pieces.at(-1);
        const of = `${KIND[show]}:${name}`;
        return [
          h("button", { class: "pick", "data-of": of, "aria-pressed": String(page.picked === of), onclick: () => page.pick(of) }, name),
          h("div", { class: "lane", role: "img", "aria-label": `${name}: ${last.state} since ${moment(last.from)}` }, parts, h("u", { hidden: true })),
        ];
      };
      const focused = rows.contains(document.activeElement) ? document.activeElement.dataset.of : null;
      rows.replaceChildren(...things.slice(0, MOST).flatMap(lane));
      if (focused) [...rows.querySelectorAll(".pick")].find((el) => el.dataset.of === focused)?.focus({ preventScroll: true });
      rows.hidden = things.length === 0;
      const more = things.length - MOST;
      setText(note, problem || (things.length ? (more > 0 ? `${more} more did not change.` : "") : known ? emptyWords(feed.source(show), "Nothing ran in this time.") : "The history is on its way."));
      mark();
    }

    let picked;
    const tile = {
      update() {
        if (performance.now() - asked > ASK_EVERY) load();
        const changed = follow();
        if (!changed && picked === page.picked && performance.now() - drawn < DRAW_EVERY) return;
        picked = page.picked;
        // What is under the pointer stays where it is.
        if (cursor.at === null || changed || drawn < 0) draw();
      },
      stop() {
        stopped = true;
        unfollow();
        // The pointer may have been here, and cannot leave any more.
        cursor.point(null);
      },
    };
    return tile;
  },
};
