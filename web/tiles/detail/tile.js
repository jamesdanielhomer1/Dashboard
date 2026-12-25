// Everything about one thing: what was selected in another tile. No settings.

import { actionBar, offersFor, openers } from "../../doing.js";
import { h, setText } from "../../dom.js";
import { share } from "../../facts.js";
import { duration, join, memory, moment, storage } from "../../format.js";
import { spark } from "../../plot.js";
import { addressOf, dotOf, find, launcherOf, listOf, newerImage, pageLink, split, troubleOf, wayOf, wordOf } from "../../things.js";
import { healthOf } from "../drives/tile.js";
import { checkWords } from "../pools/tile.js";

const size = (bytes) => bytes && join(storage(bytes));
const count = (n) => (n ? String(n) : "");
/** Something that should be none. */
const none = (n) => (n === null ? "" : n ? h("span", { class: "bad" }, n.toLocaleString()) : "0");
/** Kinds whose use of the server changes all the time. */
const MOVING = ["container", "vm"];
/** How much memory something takes now. For a virtual machine, `memory` is what it was given. */
const using = (thing) => ("used" in thing ? thing.used : thing.memory);
/** What stays much the same, in parts of a year. */
const HOURS_A_YEAR = 8766;
const TESTS_SHOWN = 4;

/** Names and values for each kind. What is empty is left out. */
const FACTS = {
  container: (c) => [
    ["Image", c.image],
    ["About", c.about],
    ["Project", c.project],
    ["Port", c.ports.map((port) => `${port.address ? `${port.address}:` : ""}${port.outside} to ${port.inside}`).join(", ")],
    ["Restarts", count(c.restarts)],
    ["Update", { true: "available", false: "current" }[c.newer]],
  ],
  service: (s) => [
    ["About", s.about],
    ["Memory", s.memory && join(memory(s.memory))],
    ["Process", count(s.pid)],
    ["At boot", s.boot],
    ["Restarts", count(s.restarts)],
  ],
  vm: (v) => [
    ["CPUs", count(v.cpus)],
    ["Memory", v.memory && join(memory(v.memory))],
    ["IP", v.address ?? "none"],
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
    ["Overall health", healthOf(d)],
    ["Temperature", d.temperature === null ? "" : `${d.temperature}°C`],
    ["Power-on time", d.hours === null ? "" : `${d.hours.toLocaleString()} h${d.hours > HOURS_A_YEAR / 10 ? `, ${(d.hours / HOURS_A_YEAR).toFixed(1)} years` : ""}`],
    ["Reallocated sectors", none(d.moved)],
    ["Pending sectors", none(d.waiting)],
    ["CRC errors", none(d.crc)],
    ["Life left", d.worn === null ? "" : `${Math.max(0, 100 - d.worn)}%`],
  ],
};

/** The tests that a drive did itself, and the one that runs. */
function testsOf({ kind, test, tests, hours }) {
  if (test === null && !tests.length) return null;
  // Drives that are no NVMe count the hours of their tests from 0 again after 65,535.
  const since = (then) => (kind !== "NVMe" && hours > 65_535 ? (hours - then) % 65_536 : Math.max(0, hours - then));
  const ago = (test) => (test.hours === null || hours === null ? "" : `${duration(since(test.hours) * 3_600_000)} of use ago`);
  return [
    h("h4", {}, "Self-tests"),
    test !== null && h("div", { class: "facts" }, share(test), h("p", {}, `Test, ${test}%`)),
    h("ul", { class: "tests" }, tests.slice(0, TESTS_SHOWN).map((test) => h("li", {}, h("span", {}, test.name, h("small", { class: "muted" }, ago(test))), h("span", { class: test.good ? "" : "bad" }, test.result)))),
  ];
}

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
    const tests = h("div", {});
    const [cpu, used] = [["CPU", "--line1"], ["Memory", "--link"]].map(([words, colour]) => ({ value: h("strong"), line: h("canvas", { "aria-hidden": "true" }), words, colour }));
    const figures = h("div", { class: "figures" }, [cpu, used].map(({ value, line, words }) => h("div", {}, value, h("small", { class: "muted" }, words), line)));
    figures.hidden = true;
    body.append(head, figures, doing, facts, tests);

    /** How busy a container or virtual machine is, with a line of the last readings. It changes often, so it is not drawn anew. */
    function drawFigures(kind, thing) {
      figures.hidden = !MOVING.includes(kind) || !thing || (thing.cpu === null && using(thing) === null);
      if (figures.hidden) return;
      const trail = page.feed.trails.get(kind === "vm" ? `vm:${thing.name}` : thing.name) ?? { cpu: [], memory: [] };
      setText(cpu.value, thing.cpu === null ? "–" : `${thing.cpu.toFixed(1)}%`);
      setText(used.value, using(thing) === null ? "–" : join(memory(using(thing))));
      spark(cpu.line, trail.cpu, { colour: cpu.colour, least: 1 });
      spark(used.line, trail.memory, { colour: used.colour });
    }

    /** The buttons stay as they are while nothing changes, so that the focus stays too. */
    function drawDoing(kind, thing, trouble) {
      const able = thing && !trouble;
      const offers = able && offersFor(`${kind}:${thing.name}`, wayOf(thing), () => body.isConnected && api.update());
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
        const found = of && find(page.feed, of);
        const thing = found && kind === "container" ? { ...found, newer: newerImage(page.feed, found) } : found;
        const now = page.feed.serverNow(performance.now()) ?? Date.now();
        const trouble = thing ? troubleOf(page.feed, kind) : "";
        const since = thing?.since && !trouble && now > thing.since ? `${moment(thing.since)}, ${duration(now - thing.since)}` : "";
        const pages = launcherOf(page.feed).list.filter((item) => `${item.kind}:${item.of}` === of).flatMap((item) => item.pages);
        drawDoing(kind, thing, trouble);
        drawFigures(kind, trouble ? null : thing);
        const steady = kind === "vm" ? { ...thing, cpu: 0, used: 0 } : { ...thing, cpu: 0, memory: 0 };
        const text = JSON.stringify([of, MOVING.includes(kind) ? steady : thing, since, pages, trouble]);
        if (text === shown) return;
        shown = text;
        if (!thing) {
          const gone = of && listOf(page.feed, kind).length > 0;
          facts.replaceChildren();
          tests.replaceChildren();
          head.replaceChildren(h("p", { class: "muted" }, gone ? `${name} is no longer on this server.` : "Select a container, service, virtual machine, pool or drive in another tile to see it here."));
          return;
        }
        const links = pages.map((one) => addressOf(one)).filter(Boolean).map((address) => h("div", {}, pageLink(address, {}, address)));
        const lines = [...FACTS[kind](thing), ["Since", since], ["Web page", links.length ? links : ""]].filter(([, value]) => value);
        head.replaceChildren(
          h("div", { class: "headline" }, dotOf(trouble ? "" : thing.state), h("h3", {}, thing.name), trouble ? h("span", { class: "muted" }, `was ${thing.state}`) : wordOf(thing.state)),
          ...(trouble ? [h("p", { class: "bad" }, `This is what was seen last: ${trouble}`)] : []),
          ...(thing.why ? [h("p", { class: "bad" }, thing.why)] : []),
        );
        tests.replaceChildren(...[(kind === "drive" && testsOf(thing)) || []].flat().filter(Boolean));
        facts.replaceChildren(...lines.flatMap(([word, value]) => [h("dt", {}, word), h("dd", {}, value)]));
      },
    };
    return api;
  },
};
