// The search box over the page. Typing a service's name and Enter opens its web page.

import { h, icon, openDialog, toast } from "./dom.js";
import { addressOf, launcherOf, levelOf, listOf, troubleOf } from "./things.js";

const MOST = 40;
const PICTURES = { container: "box", service: "gear", vm: "vm", pool: "disk", drive: "disk" };
const WORDS = { vm: "virtual machine" };

/** How well a name fits: 0 is the name itself, and Infinity is not at all. */
export function rank(typed, name, about = "") {
  const word = typed.trim().toLowerCase();
  const text = name.toLowerCase();
  if (!word) return 3;
  if (text === word) return 0;
  if (text.startsWith(word)) return 1;
  if (text.split(/[^\p{L}\p{N}]+/u).some((part) => part.startsWith(word))) return 2;
  if (text.includes(word)) return 3;
  // Several words, in any order.
  const all = `${text} ${about.toLowerCase()}`;
  return word.split(/\s+/).every((part) => all.includes(part)) ? 4 : Infinity;
}

/** The entries that fit, best first. Entries that fit equally well keep their order. */
export function results(typed, entries) {
  // Before anything is typed, the places to go come first, as the page lists them.
  if (!typed.trim()) return [...entries.filter((entry) => !entry.first), ...entries.filter((entry) => entry.first)].slice(0, MOST);
  // A web page wins from the container that serves it, whenever the page fits by its name.
  const score = (entry) => {
    const fit = rank(typed, entry.name, entry.about ?? "");
    return entry.first && fit < 4 ? fit - 10 : fit;
  };
  return entries
    .map((entry) => [score(entry), entry])
    .filter(([fit]) => fit < Infinity)
    .toSorted(([a], [b]) => a - b)
    .slice(0, MOST)
    .map(([, entry]) => entry);
}

/**
 * Everything that can be found. `commands` are entries that the page adds itself.
 * `act(of, op)` does something to a thing.
 */
export function entriesOf(feed, show, commands, here = location.hostname, act = null) {
  const off = (state) => ["stopped", "failed", "missing", "finished", "paused"].includes(state);
  const canStart = (kind, state) => ["stopped", "failed", "shut off", "crashed"].includes(state) || (state === "finished" && kind === "container");
  const doings = (kind, { name, state }) => {
    if (!act || !["container", "service", "vm"].includes(kind)) return [];
    const one = (verb, op, picture) => ({ name: `${verb} ${name}`, about: WORDS[kind] ?? kind, icon: picture, run: () => act(`${kind}:${name}`, `${kind}.${op}`) });
    if (kind === "vm" && state === "running") return [one("Shut down", "shutdown", "power"), one("Reboot", "reboot", "restart"), one("Force stop", "kill", "close")];
    if (canStart(kind, state)) return [one("Start", "start", "play")];
    return state === "running" ? [one("Restart", "restart", "restart"), one("Stop", "stop", "stop")] : [];
  };
  const pages = launcherOf(feed).list.flatMap((item) => {
    const thing = item.kind && `${item.kind}:${item.of}`;
    const links = item.pages.map((page) => ({ page, address: addressOf(page, here) })).filter(({ address }) => address);
    if (item.kind && off(item.state)) return [{ first: true, name: item.name, about: `${item.state}, so its page cannot open`, icon: "out", level: levelOf(item.state), run: () => show(thing) }];
    if (!links.length) return thing ? [{ name: item.name, about: item.about, icon: "grid", level: levelOf(item.state), run: () => show(thing) }] : [];
    return links.map(({ page, address }) => ({
      first: true,
      name: item.name,
      about: links.length > 1 ? `Open port ${page.port}` : "Open its web page",
      icon: "out",
      level: levelOf(item.state),
      address,
    }));
  });
  const things = ["container", "service", "vm", "pool", "drive"].flatMap((kind) =>
    listOf(feed, kind).flatMap((thing) => {
      const old = troubleOf(feed, kind);
      const shown = { icon: PICTURES[kind], name: thing.name, about: `${WORDS[kind] ?? kind}, ${old ? "was " : ""}${thing.state}`, level: old ? "off" : levelOf(thing.state), run: () => show(`${kind}:${thing.name}`) };
      return [shown, ...(old ? [] : doings(kind, thing))];
    }),
  );
  return [...pages, ...commands, ...things];
}

let open = false;

/** `entries()` is asked again for every letter, so what is found is what is there now. */
export function openSearch(entries) {
  if (open) return;
  open = true;
  let found = [];
  let at = 0;
  const list = h("ul", { id: "found", role: "listbox", "aria-label": "Results" });
  const input = h("input", { type: "text", role: "combobox", "aria-expanded": "true", "aria-controls": "found", "aria-label": "Search", placeholder: "Type an app to open it, or a command, tile or service", autocomplete: "off", spellcheck: "false" });
  const none = h("p", { class: "note", role: "status" });

  function move(to) {
    at = to;
    [...list.children].forEach((el, i) => el.setAttribute("aria-selected", String(i === at)));
    list.children[at]?.scrollIntoView({ block: "nearest" });
    if (found.length) input.setAttribute("aria-activedescendant", `found-${at}`);
    else input.removeAttribute("aria-activedescendant");
  }

  function draw() {
    found = results(input.value, entries());
    list.replaceChildren(
      ...found.map((entry, i) =>
        h("li", { id: `found-${i}`, role: "option", onclick: () => choose(entry), onpointermove: () => at !== i && move(i) }, icon(entry.icon ?? "bolt"), h("span", {}, entry.name), entry.key ? h("kbd", {}, entry.key) : h("small", { class: ["warning", "critical"].includes(entry.level) ? "bad" : "" }, entry.about ?? "")),
      ),
    );
    none.textContent = found.length ? "" : "Nothing has that name.";
    move(0);
  }

  function choose(entry) {
    if (!entry) return;
    close();
    if (!entry.address) entry.run();
    // Without `noopener` the browser says whether it opened. The new page gets no way back.
    else if (!openPage(entry.address)) toast(`Your browser did not allow a new tab. The page is at ${entry.address}`);
  }

  const { dialog, close } = openDialog("Search", () => [input, list, none]);
  dialog.classList.add("search");
  dialog.addEventListener("close", () => (open = false));
  dialog.addEventListener("click", (event) => event.target === dialog && close());
  input.addEventListener("input", draw);
  input.addEventListener("keydown", (event) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step && found.length) {
      event.preventDefault();
      move((at + step + found.length) % found.length);
    } else if (event.key === "Enter") {
      event.preventDefault();
      choose(found[at]);
    }
  });
  draw();
  input.focus();
}

function openPage(address) {
  const opened = window.open("about:blank", "_blank");
  if (!opened) return false;
  opened.opener = null;
  opened.location.replace(address);
  return true;
}
