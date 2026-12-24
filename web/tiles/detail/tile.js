// Everything about one thing: what was selected in another tile. No settings.

import { actionBar, offersFor } from "../../doing.js";
import { h, icon } from "../../dom.js";
import { duration, join, memory, moment, storage } from "../../format.js";
import { addressOf, find, launcherOf, listOf, pageLink, split, stateOf, troubleOf } from "../../things.js";
import { checkWords } from "../pools/tile.js";

const size = (bytes) => bytes && join(storage(bytes));
const count = (n) => (n ? String(n) : "");

/** Names and values for each kind. What is empty is left out. */
const FACTS = {
  container: (c) => [
    ["About", c.about],
    ["Image", c.image],
    ["Project", c.project],
    ["Processor", c.cpu === null ? "" : `${c.cpu.toFixed(1)}%`],
    ["Memory", c.memory === null ? "" : join(memory(c.memory))],
    ["Ports", c.ports.map((port) => `${port.address ? `${port.address}:` : ""}${port.outside} to ${port.inside}`).join(", ")],
    ["Restarts", count(c.restarts)],
  ],
  service: (s) => [
    ["About", s.about],
    ["Memory", s.memory && join(memory(s.memory))],
    ["Process", count(s.pid)],
    ["With the server", s.boot],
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
    const facts = h("div", {});
    const doing = h("div", {});
    body.append(facts, doing);

    /** The buttons stay as they are while nothing changes, so that the focus stays too. */
    function drawDoing(kind, thing, trouble) {
      const able = thing && !trouble && (kind === "container" || kind === "service");
      const offers = able && offersFor(`${kind}:${thing.name}`, `${thing.state} ${thing.boot ?? ""}`, () => body.isConnected && api.update());
      const text = JSON.stringify([able && thing.name, offers]);
      if (text === offersOf) return;
      offersOf = text;
      if (!offers) return doing.replaceChildren();
      const bar = actionBar(offers, thing.name);
      if (kind === "container" && page.server.terminal && page.openTerminal && ["running", "unhealthy"].includes(thing.state))
        bar.append(h("button", { class: "button small", onclick: () => page.openTerminal(thing.name) }, icon("terminal"), "Terminal"));
      doing.replaceChildren(bar);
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
        const text = JSON.stringify([of, thing, since, pages, trouble]);
        if (text === shown) return;
        shown = text;
        if (!thing) {
          const gone = of && listOf(page.feed, kind).length > 0;
          facts.replaceChildren(h("p", { class: "muted" }, gone ? `${name} is no longer on this server.` : "Select a container, service, pool or drive in another tile to see it here."));
          return;
        }
        const links = pages.map((one) => addressOf(one)).filter(Boolean).map((address) => h("div", {}, pageLink(address, {}, address)));
        const lines = [["Since", since], ...FACTS[kind](thing), ["Web page", links.length ? links : ""]].filter(([, value]) => value);
        facts.replaceChildren(
          h("div", { class: "headline" }, h("h3", {}, thing.name), trouble ? h("span", { class: "muted" }, `was ${thing.state}`) : stateOf(thing.state)),
          ...(trouble ? [h("p", { class: "bad" }, `This is what was seen last: ${trouble}`)] : []),
          ...(thing.why ? [h("p", { class: "bad" }, thing.why)] : []),
          h("dl", {}, lines.flatMap(([word, value]) => [h("dt", {}, word), h("dd", {}, value)])),
        );
      },
    };
    return api;
  },
};
