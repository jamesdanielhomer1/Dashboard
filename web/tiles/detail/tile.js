// Everything about one thing: what was selected in another tile. No settings.

import { actionBar, offersFor, openers } from "../../doing.js";
import { h, setText } from "../../dom.js";
import { duration, join, memory, moment, storage } from "../../format.js";
import { spark } from "../../plot.js";
import { addressOf, dotOf, find, launcherOf, listOf, pageLink, split, troubleOf, wordOf } from "../../things.js";
import { checkWords } from "../pools/tile.js";

const size = (bytes) => bytes && join(storage(bytes));
const count = (n) => (n ? String(n) : "");

/** Names and values for each kind. What is empty is left out. */
const FACTS = {
  container: (c) => [
    ["Image", c.image],
    ["About", c.about],
    ["Project", c.project],
    ["Port", c.ports.map((port) => `${port.address ? `${port.address}:` : ""}${port.outside} to ${port.inside}`).join(", ")],
    ["Restarts", count(c.restarts)],
  ],
  service: (s) => [
    ["About", s.about],
    ["Memory", s.memory && join(memory(s.memory))],
    ["Process", count(s.pid)],
    ["At boot", s.boot],
    ["Restarts", count(s.restarts)],
  ],
  pool: (p) => [
    ["Kind", [p.kind, p.level].filter(Boolean).join(" ")],
    ["Size", size(p.size)],
    ["Used", size(p.used)],
    ["Free", size(p.free)],
    ["Check", p.check && checkWords(p.check)],
  ],
  drive: (d) => [
    ["Model", d.model],
    ["Kind", d.kind],
    ["Size", size(d.size)],
    ["Temperature", d.temperature === null ? "" : `${d.temperature}°C`],
    ["Switched on for", d.hours === null ? "" : `${d.hours.toLocaleString()} hours`],
    ["Worn", d.worn === null ? "" : `${d.worn}%`],
  ],
};

export default {
  title: () => "Details",
  least: [250, 200, 460],
  metrics: () => [],

  /** `of` is for showing one thing whatever is selected; a dashboard file cannot set it. */
  create(body, { of: fixed }, page) {
    let shown = "";
    let offersOf = "";
    const head = h("div", {});
    const facts = h("dl", {});
    const doing = h("div", {});
    const [cpu, used] = [["CPU", "--line1"], ["Memory", "--link"]].map(([words, colour]) => ({ value: h("strong"), line: h("canvas", { "aria-hidden": "true" }), words, colour }));
    const figures = h("div", { class: "figures" }, [cpu, used].map(({ value, line, words }) => h("div", {}, value, h("small", { class: "muted" }, words), line)));
    figures.hidden = true;
    body.append(head, figures, doing, facts);

    /** How busy a container is, with a line of the last readings. It changes often, so it is not drawn anew. */
    function drawFigures(kind, thing) {
      figures.hidden = kind !== "container" || !thing || (thing.cpu === null && thing.memory === null);
      if (figures.hidden) return;
      const trail = page.feed.trails.get(thing.name) ?? { cpu: [], memory: [] };
      setText(cpu.value, thing.cpu === null ? "–" : `${thing.cpu.toFixed(1)}%`);
      setText(used.value, thing.memory === null ? "–" : join(memory(thing.memory)));
      spark(cpu.line, trail.cpu, { colour: cpu.colour, least: 1 });
      spark(used.line, trail.memory, { colour: used.colour });
    }

    /** The buttons stay as they are while nothing changes, so that the focus stays too. */
    function drawDoing(kind, thing, trouble) {
      const able = thing && !trouble && (kind === "container" || kind === "service");
      const offers = able && offersFor(`${kind}:${thing.name}`, `${thing.state} ${thing.boot ?? ""}`, () => body.isConnected && api.update());
      // The window about one thing shows its log already.
      const more = able ? openers(page, `${kind}:${thing.name}`, thing.state).filter((one) => !fixed || one.icon !== "log") : [];
      const text = JSON.stringify([able && thing.name, offers, more]);
      if (text === offersOf) return;
      offersOf = text;
      if (!offers) return doing.replaceChildren();
      doing.replaceChildren(actionBar(offers, thing.name, more));
    }

    const api = {
      update() {
        const of = fixed ?? page.picked;
        const [kind, name] = split(of);
        const thing = of && find(page.feed, of);
        const now = page.feed.serverNow(performance.now()) ?? Date.now();
        const trouble = thing ? troubleOf(page.feed, kind) : "";
        const since = thing?.since && !trouble && now > thing.since ? `${moment(thing.since)}, ${duration(now - thing.since)}` : "";
        const pages = launcherOf(page.feed).list.filter((item) => `${item.kind}:${item.of}` === of).flatMap((item) => item.pages);
        drawDoing(kind, thing, trouble);
        drawFigures(kind, trouble ? null : thing);
        const { cpu: _cpu, memory: _memory, ...steady } = thing ?? {};
        const text = JSON.stringify([of, kind === "container" ? steady : thing, since, pages, trouble]);
        if (text === shown) return;
        shown = text;
        if (!thing) {
          const gone = of && listOf(page.feed, kind).length > 0;
          facts.replaceChildren();
          head.replaceChildren(h("p", { class: "muted" }, gone ? `${name} is no longer on this server.` : "Select a container, service, pool or drive in another tile to see it here."));
          return;
        }
        const links = pages.map((one) => addressOf(one)).filter(Boolean).map((address) => h("div", {}, pageLink(address, {}, address)));
        const lines = [...FACTS[kind](thing), ["Since", since], ["Web page", links.length ? links : ""]].filter(([, value]) => value);
        head.replaceChildren(
          h("div", { class: "headline" }, dotOf(trouble ? "" : thing.state), h("h3", {}, thing.name), trouble ? h("span", { class: "muted" }, `was ${thing.state}`) : wordOf(thing.state)),
          ...(trouble ? [h("p", { class: "bad" }, `This is what was seen last: ${trouble}`)] : []),
          ...(thing.why ? [h("p", { class: "bad" }, thing.why)] : []),
        );
        facts.replaceChildren(...lines.flatMap(([word, value]) => [h("dt", {}, word), h("dd", {}, value)]));
      },
    };
    return api;
  },
};
