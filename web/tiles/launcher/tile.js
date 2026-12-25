// The services a person uses, each with a link to its web page, what it does now and how fast it
// answers. No settings: the list comes from the containers and from services.yaml on the server.

import { h, setText } from "../../dom.js";
import { duration, join, memory } from "../../format.js";
import { spark } from "../../plot.js";
import { emptyWords } from "../../table.js";
import { addressOf, find, launcherOf, levelOf, newerImage, pageLink } from "../../things.js";

const FILE = "/etc/mainlib/services.yaml";

/** One or two letters to know it by. */
export const lettersOf = ({ icon, name }) => icon ?? name.slice(0, 2);

const WORDS = { running: "Up", healthy: "Up", unhealthy: "Up", starting: "Starting for", stopped: "Off for", failed: "Off for", finished: "Finished" };

/** "Up 3d 4h". Nothing if the server does not know, such as how long a container is paused. */
export function timeOf({ kind, of, state }, feed, now) {
  const since = kind && find(feed, `${kind}:${of}`)?.since;
  if (!since || now < since) return "";
  if (!WORDS[state]) return "";
  return `${WORDS[state]} ${duration(now - since)}${state === "finished" ? " ago" : ""}`;
}

/** Whether it can be used, as far as the server knows. A service that did its work and finished counts as on. */
export const working = ({ kind, state }) => !kind || !["stopped", "failed", "missing", "paused", ...(kind === "service" ? [] : ["finished"])].includes(state);

/** The page to open: the first one that this browser can reach. */
const mainPage = (item) => (working(item) ? item.pages.map((page) => ({ ...page, address: addressOf(page) })).find((page) => page.address) : undefined);

/** The line above the list: how many answer, and how fast. */
export function sumOf(items) {
  const times = items.filter((item) => levelOf(item.state) === "ok").flatMap((item) => mainPage(item)?.ms ?? []);
  const up = items.filter((item) => levelOf(item.state) === "ok").length;
  const mean = times.reduce((sum, ms) => sum + ms, 0) / times.length;
  return [`${up} of ${items.length} answering`, times.length ? `${mean.toFixed(0)} ms on average` : ""];
}

const capital = (word) => word.charAt(0).toUpperCase() + word.slice(1);

/** What it is doing, in words: the load of a container or virtual machine, or the reason why it is off. */
export function doingOf({ kind, of, state, why }, feed) {
  if (why) return capital(why);
  const thing = (["container", "vm"].includes(kind) && levelOf(state) !== "critical" && find(feed, `${kind}:${of}`)) || {};
  const { cpu = null } = thing;
  // The memory of a virtual machine is what it was given.
  const used = (kind === "vm" ? thing.used : thing.memory) ?? null;
  return cpu === null || used === null ? capital(state) : `${cpu.toFixed(1)}% CPU, ${join(memory(used))} memory`;
}

/** One service. The numbers in it change often and are filled in later. */
function row(item, page) {
  const { name, about, state, kind, of, pages } = item;
  const level = levelOf(state);
  const main = mainPage(item);
  const thing = kind && `${kind}:${of}`;
  const more = working(item) ? pages.map((one) => ({ ...one, address: addressOf(one) })).filter((one) => one.address !== main?.address) : [];
  const links = more.flatMap(({ address, port, path }) => [address ? pageLink(address, {}, `Port ${port}${path && path !== "/" ? path : ""}`) : `Port ${port} opens on the server itself only`, " "]);
  const doing = h("span", { class: level === "critical" || (thing && !working(item) && state !== "finished") ? "bad" : "" });
  const time = h("small", { class: "muted" });
  const speed = main && level === "ok" && main.ms !== null && main.ms !== undefined;
  const ms = h("span", { class: "number" });
  const line = speed && h("canvas", { "aria-hidden": "true" });
  const words = speed ? ms : capital(state);
  const answer = thing
    ? h("button", { class: `pick speed ${level}`, "aria-label": `${name}: ${state}. Show details`, title: "Show details and log", onclick: () => page.pick(thing) }, line, words)
    : h("span", { class: `speed ${level}` }, line, words);

  function button() {
    const start = !working(item) && { stopped: ["Start", "start"], failed: ["Start", "start"], finished: ["Start", "start"], paused: ["Resume", "unpause"] }[state];
    if (thing && start && (kind === "container" || start[1] === "start")) return h("button", { class: "button", "aria-label": `${start[0]} ${name}`, onclick: () => page.act(thing, `${kind}.${start[1]}`) }, start[0]);
    return main ? pageLink(main.address, { class: "button", "aria-label": `Open ${name}`, title: main.address }, "Open") : h("small", { class: "muted" }, "No web page");
  }

  const el = h(
    "li",
    { class: "service-row", onclick: (event) => thing && !event.target.closest("a, button") && getSelection().isCollapsed && page.pick(thing) },
    h("span", { class: "letters", "aria-hidden": "true" }, lettersOf(item)),
    h("div", { class: "who" }, main ? pageLink(main.address, { class: "name", title: `Open ${main.address}` }, name) : h("b", {}, name), about && h("small", { class: "muted" }, about)),
    h("div", { class: "what" }, doing, time, links.length > 0 && h("small", { class: "muted" }, links)),
    answer,
    h("div", { class: "go" }, button()),
  );
  return {
    el,
    update(now, feed, at) {
      setText(doing, doingOf(now, feed));
      const newer = kind === "container" && newerImage(feed, find(feed, thing) ?? {});
      setText(time, [timeOf(now, feed, at), newer && "update available"].filter(Boolean).join(", "));
      if (!speed) return;
      const { ms: last, recent } = mainPage(now);
      setText(ms, `${last} ms`);
      spark(line, recent ?? []);
    },
  };
}

/** What a row is built from. The rest is filled in with every reading. */
const partsOf = ({ pages, why: _why, ...item }) => JSON.stringify([item, pages.map(({ ms, recent: _recent, ...page }) => [page, ms === null || ms === undefined])]);

export default {
  title: () => "Your services",
  least: [270, 200],
  metrics: () => ["launcher"],

  create(body, _settings, page) {
    const [up, speed] = [h("b"), h("span", { class: "muted" })];
    const sum = h("p", { class: "sum" }, up, speed);
    const rows = h("ul", { class: "service-rows" });
    const note = h("p", { class: "note", role: "status" });
    const wrong = h("p", { class: "note bad", role: "status" });
    body.append(wrong, sum, h("div", { class: "scroll", tabindex: "0", role: "region", "aria-label": "Your services" }, rows, note));
    let shown = [];
    let parts = "";
    return {
      update() {
        const { list, problem } = launcherOf(page.feed);
        const now = page.feed.serverNow(performance.now()) ?? Date.now();
        setText(wrong, problem ? `${FILE} has a mistake, so the last good list is shown. ${problem}` : "");
        setText(note, list.length ? "" : emptyWords(page.feed.source("launcher"), `Containers with a web page appear here by themselves. Add others in ${FILE}.`));
        sum.hidden = !list.length;
        const [first, second] = list.length ? sumOf(list) : ["", ""];
        setText(up, first);
        setText(speed, second);
        const text = JSON.stringify(list.map(partsOf));
        if (text !== parts) {
          parts = text;
          const at = [...rows.querySelectorAll("a, button")].indexOf(document.activeElement);
          shown = list.map((item) => row(item, page));
          rows.replaceChildren(...shown.map(({ el }) => el));
          if (at >= 0) rows.querySelectorAll("a, button")[at]?.focus({ preventScroll: true });
        }
        list.forEach((item, i) => shown[i].update(item, page.feed, now));
      },
    };
  },
};
