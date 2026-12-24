// The search box over the page. Typing a service's name and Enter opens its web page.

import { h, openDialog, toast } from "./dom.js";
import { addressOf, launcherOf, levelOf, listOf, troubleOf } from "./things.js";

const MOST = 12;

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
 * `start(of)` starts something that is off.
 */
export function entriesOf(feed, show, commands, here = location.hostname, start = null) {
  const off = (state) => ["stopped", "failed", "missing", "finished", "paused"].includes(state);
  const startOf = (of, name, state) => (start && of && (["stopped", "failed"].includes(state) || (state === "finished" && of.startsWith("container:"))) ? [{ name: `Start ${name}`, about: `It is ${state}`, level: "off", run: () => start(of) }] : []);
  const pages = launcherOf(feed).list.flatMap((item) => {
    const thing = item.kind && `${item.kind}:${item.of}`;
    const links = item.pages.map((page) => ({ page, address: addressOf(page, here) })).filter(({ address }) => address);
    if (item.kind && off(item.state)) return [{ first: true, name: item.name, about: `${item.state}, so its page cannot open`, level: levelOf(item.state), run: () => show(thing) }, ...startOf(thing, item.name, item.state)];
    if (!links.length) return thing ? [{ name: item.name, about: item.about, level: levelOf(item.state), run: () => show(thing) }] : [];
    return links.map(({ page, address }) => ({
      first: true,
      name: item.name,
      about: links.length > 1 ? `Open port ${page.port}` : "Open its web page",
      level: levelOf(item.state),
      address,
    }));
  });
  const things = ["container", "service", "pool", "drive"].flatMap((kind) =>
    listOf(feed, kind).map((thing) => {
      const old = troubleOf(feed, kind);
      return { name: thing.name, about: `${kind}, ${old ? "was " : ""}${thing.state}`, level: old ? "off" : levelOf(thing.state), run: () => show(`${kind}:${thing.name}`) };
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
  const input = h("input", { class: "input", type: "text", role: "combobox", "aria-expanded": "true", "aria-controls": "found", "aria-label": "Search", placeholder: "Name of a service, container or dashboard", autocomplete: "off", spellcheck: "false" });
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
        h("li", { id: `found-${i}`, role: "option", onclick: () => choose(entry), onpointermove: () => at !== i && move(i) }, h("span", { class: "state", "data-level": entry.level ?? "none" }, h("b", {}, entry.name)), h("span", { class: "muted" }, entry.about ?? "")),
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
