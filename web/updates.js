// The updates that wait: a window with one card for each package, in the words of the package
// itself. It only shows them; a person installs them in the terminal.

import { api } from "./api.js";
import { h, openDialog } from "./dom.js";
import { duration, join, storage } from "./format.js";
import { pageLink } from "./things.js";

export const updatesOf = (feed) => feed.source("updates").details;

const many = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;

/** What to say first: { text, fixes, restart }. Nothing while it is not known. */
export function summary(details) {
  if (!details) return null;
  const { packages, restart } = details;
  const fixes = packages.filter((one) => one.security);
  const waits = restart.kernel ? `Linux ${restart.kernel} is installed. Restart the server to start using it.` : restart.needed ? "Restart the server to finish an update." : "";
  return {
    text: packages.length ? `${many(packages.length, "update")} ready` : "Everything is up to date",
    fixes: fixes.length ? `${fixes.length === 1 ? "1 security fix" : `${fixes.length} security fixes`}: ${fixes.slice(0, 3).map((one) => one.name).join(", ")}${fixes.length > 3 ? " and more" : ""}` : "",
    restart: waits,
  };
}

/** A word for what stands out about a package. */
export const tagOf = (one) => (one.security ? h("span", { class: "tag critical" }, "security") : one.restart ? h("span", { class: "tag" }, "restart") : "");

const GROUPS = {
  all: ["All", () => true],
  security: ["Security", (one) => one.security],
  restart: ["With a restart", (one) => one.restart],
};

/** Notes that were read already, by name and version. They stay the same. */
const read = new Map();

function changes(one) {
  const key = `${one.name} ${one.new}`;
  const show = h("div", { class: "changes" });
  const box = h("details", { ontoggle: load }, h("summary", {}, "What changes"), show);

  async function load() {
    if (!box.open || show.childElementCount) return;
    if (!read.has(key)) {
      show.replaceChildren(h("p", { class: "muted", role: "status" }, "Fetching the notes of its makers."));
      try {
        read.set(key, (await api("GET", `updates/notes?name=${encodeURIComponent(one.name)}`, undefined, 60_000)).notes);
      } catch (error) {
        const again = h("button", { class: "button small", onclick: () => (show.replaceChildren(), load()) }, "Try again");
        show.replaceChildren(h("p", { class: "bad" }, `${error.message} ${error.hint}`), again);
        return;
      }
    }
    const notes = read.get(key);
    show.replaceChildren(notes ? h("pre", { tabindex: "0" }, notes) : h("p", { class: "muted" }, "Its makers left no notes about this version."));
  }
  return box;
}

function card(one) {
  const about = one.about && one.about !== one.title ? one.about : "";
  const facts = [
    one.size !== null && `${join(storage(one.size))} to download`,
    one.restart && "used after a restart of the server",
    !one.old && "new, comes along with the others",
  ].filter(Boolean);
  return h(
    "li",
    { "data-package": one.name },
    h("div", { class: "headline" }, h("h3", {}, one.title || one.name), tagOf(one)),
    h("p", { class: "muted" }, one.title ? `${one.name}, ` : "", one.old ? `${one.old} to ` : "", h("b", {}, one.new)),
    h("p", { class: "about" }, about || (one.title ? "" : "This package does not say what it is.")),
    h("p", { class: "muted" }, facts.join(", "), one.homepage && [facts.length ? ". " : "", pageLink(one.homepage, {}, "Its web page")]),
    changes(one),
  );
}

/** Opens the window, at one package if `name` is given. `page` is what tiles get. */
export function openUpdates(page, name = null) {
  const { feed } = page;
  let group = "all";
  let shown = "";
  const words = h("div", { class: "updates-words" });
  const choice = h("div", { class: "doing", role: "group", "aria-label": "Show" });
  const list = h("ul", { class: "packages" });
  const foot = h("div", {});
  const { dialog, close } = openDialog("Updates", () => [words, choice, list, foot], { wide: true });

  function draw() {
    const { state, error } = feed.source("updates");
    const details = updatesOf(feed);
    const age = details?.fetched ? duration((feed.serverNow(performance.now()) ?? Date.now()) - details.fetched) : null;
    const text = JSON.stringify([details, group, state, error, age]);
    if (text === shown) return;
    shown = text;
    if (!details) {
      const why = { absent: "The dashboard can read updates from apt, dnf and pacman. This server has none of them.", error }[state];
      words.replaceChildren(h("p", { role: "status" }, why ?? "The first look is on its way."));
      return;
    }
    const { packages, held } = details;
    const { text: ready, restart } = summary(details);
    const bytes = packages.reduce((sum, one) => sum + (one.size ?? 0), 0);
    const fixes = packages.filter((one) => one.security).length;
    const security = !details.marks_security ? "This package manager does not say which of them close security holes." : fixes ? `${fixes === 1 ? "One of them closes" : `${fixes} of them close`} security holes, so do not wait long.` : "None of them is marked as a security fix.";
    words.replaceChildren(
      h("p", {}, h("b", {}, `${ready}${bytes ? `, ${join(storage(bytes))} to download` : ""}. `), packages.length ? security : ""),
      ...(state === "error" ? [h("p", { class: "bad" }, `This is what was seen last: ${error}`)] : []),
      ...(restart ? [h("p", { class: "caution" }, restart)] : []),
    );
    const groups = Object.entries(GROUPS).map(([key, [label, fits]]) => [key, label, packages.filter(fits)]);
    const focus = choice.contains(document.activeElement) ? document.activeElement.dataset.key : null;
    choice.replaceChildren(
      ...(packages.length ? groups : []).map(([key, label, some]) => h("button", { class: "button small", "data-key": key, "aria-pressed": String(key === group), onclick: () => ((group = key), draw()) }, `${label} (${some.length})`)),
    );
    if (focus) choice.querySelector(`[data-key="${focus}"]`)?.focus();
    const some = groups.find(([key]) => key === group)[2];
    drawCards(some, packages.length > 0);
    foot.replaceChildren(
      h(
        "p",
        { class: "muted" },
        "This only shows updates. Install them in the terminal with ",
        h("code", {}, details.install),
        ". ",
        age ? `The server fetched its lists ${age === "less than a minute" ? "just now" : `${age} ago`}. ` : "The server has not fetched its lists yet. ",
        details.refresh === details.install ? "" : ["To look for newer ones: ", h("code", {}, details.refresh), ". "],
        held ? `${many(held, "more update")} ${held === 1 ? "is" : "are"} held back by the package manager.` : "",
      ),
      h("footer", {}, page.server.terminal && page.openTerminal && h("button", { class: "button", onclick: () => (close(), page.openTerminal()) }, "Open a terminal")),
    );
  }

  /** Cards that did not change stay, with what is open in them. */
  function drawCards(some, any) {
    const old = new Map([...list.children].map((el) => [el.dataset.text, el]));
    list.replaceChildren(
      ...some.map((one) => {
        const text = JSON.stringify(one);
        const el = old.get(text) ?? card(one);
        el.dataset.text = text;
        return el;
      }),
    );
    if (!some.length && any) list.append(h("li", { class: "muted" }, "There are no updates of this kind."));
  }

  draw();
  const at = name && [...list.children].find((el) => el.dataset.package === name);
  if (at) {
    at.classList.add("picked");
    at.scrollIntoView({ block: "start" });
    at.querySelector("details").open = true;
  }
  const timer = setInterval(draw, 1000);
  dialog.addEventListener("close", () => clearInterval(timer));
}
