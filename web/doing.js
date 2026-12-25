// Doing things to the server: the buttons, the questions before, and the password for sudo.
// The server decides what is allowed; this only shows it.

import { api } from "./api.js";
import { h, icon, openDialog, toast } from "./dom.js";
import { openMenu } from "./menu.js";
import { addressOf, find, KIND_NAMES, launcherOf, split } from "./things.js";

const ICONS = { start: "play", stop: "stop", restart: "restart", pause: "pause", unpause: "play", enable: "check", disable: "close", run: "clock", reboot: "restart", shutdown: "power", kill: "close", scrub: "disk", resume: "play", cancel: "close", short: "check", long: "check", sleep: "moon", wake: "play" };
export const iconOf = (op) => ICONS[op.split(".")[1]];
/** What stops something is red, and what starts it green. */
const toneOf = (op) => ({ stop: "stops", shutdown: "stops", kill: "stops", start: "starts", unpause: "starts" })[op.split(".")[1]] ?? "";

/** What runs right now, by action and name, so that a second click does nothing. */
const running = new Set();

/** Buttons for the same thing can be in several tiles, and all of them wait. */
function mark(name, on) {
  if (on) running.add(name);
  else running.delete(name);
  for (const button of document.querySelectorAll("[data-doing]")) if (button.dataset.doing === name) button.disabled = on;
}

/** Asks for one thing at a time. `fill(answer)` gives what is in the window. */
function question(title, fill) {
  return new Promise((resolve) => {
    let given = null;
    const { dialog } = openDialog(title, (close) => fill((value) => ((given = value), close())));
    dialog.addEventListener("close", () => resolve(given));
  });
}

const confirm = (label, warning) =>
  question("Are you sure?", (answer) => [
    h("p", {}, warning),
    h("footer", {}, h("button", { class: "button", onclick: () => answer(false) }, "Cancel"), h("button", { class: "button danger", onclick: () => answer(true) }, label)),
  ]);

/** Asks for the password of the person, for sudo. It is kept nowhere. */
function askPassword(label, problem) {
  return question(label, (answer) => {
    const input = h("input", { class: "input", id: "sudo", type: "password", autocomplete: "current-password", required: true, autofocus: true });
    const done = (event) => {
      event.preventDefault();
      answer(input.value);
      input.value = "";
    };
    return h(
      "form",
      { class: "asks", onsubmit: done },
      problem && h("p", { class: "message", role: "alert" }, problem),
      h("label", { for: "sudo" }, "Your password on this server"),
      input,
      h("p", { class: "muted" }, "It goes straight to sudo and is not kept."),
      h("footer", {}, h("button", { class: "button", type: "button", onclick: () => answer(null) }, "Cancel"), h("button", { class: "button main" }, "Go on")),
    );
  });
}

/**
 * Sends something that may need a password, until it is done or the person stops.
 * `send(password)` gives a promise of the answer. Gives null if nothing happened.
 */
export async function withPassword(label, send) {
  let password;
  let problem = "";
  for (;;) {
    let answer;
    try {
      answer = await send(password);
    } catch (error) {
      if (error.body?.needs !== "password") throw error;
      if (password !== undefined) problem = error.message;
      password = await askPassword(label, problem);
      if (password === null) return null;
      continue;
    }
    // It takes long. Asking again with the same id gives the end, and runs nothing twice.
    if (answer.done !== false) return answer;
    password = undefined;
  }
}

/** Runs an action after the questions it needs. `offer` is what the server said about it. */
export async function act({ op, target, label, warning }) {
  const name = `${op} ${target}`;
  if (running.has(name)) return;
  mark(name, true);
  try {
    // What stops with the server may be something else by now.
    if (op.startsWith("server.")) warning = (await api("GET", "actions?of=server")).actions.find((one) => one.op === op)?.warning ?? warning;
    const words = target ? `${label}: ${target}` : label;
    if (warning && !(await confirm(label, warning))) return;
    const id = crypto.randomUUID();
    const answer = await withPassword(words, (password) => api("POST", "actions", { id, op, target, confirm: Boolean(warning), password }));
    if (answer) toast(answer.text);
  } catch (error) {
    toast(`${error.message} ${error.hint ?? ""}`);
  } finally {
    mark(name, false);
  }
}

/** What the server said about each thing lately: thing → { text, offers, at }. */
const known = new Map();
const KEEP = 20_000;

/**
 * What can be done to a thing such as "container:films", or null until the server answered.
 * `state` is how the thing is now; when it changes, the server is asked again.
 * `changed()` runs when there is news.
 */
export function offersFor(of, state, changed) {
  const old = known.get(of);
  if (old && old.state === state && performance.now() - old.at < KEEP) return old.offers;
  const mine = { state, offers: old?.offers ?? null, at: performance.now() };
  known.set(of, mine);
  api("GET", `actions?of=${encodeURIComponent(of)}`)
    .then(({ actions }) => (mine.offers = actions))
    .catch(() => {})
    .finally(changed);
  return mine.offers;
}

/** The button of one action. */
export function actionButton(offer, target, { label = offer.label, small = true, picture = iconOf(offer.op) } = {}) {
  const name = `${offer.op} ${target}`;
  const able = offer.ready === "yes" || offer.ready === "sudo";
  return h(
    "button",
    {
      class: `button ${small ? "small" : ""} ${toneOf(offer.op)}`,
      disabled: !able || running.has(name),
      title: offer.why ?? (offer.ready === "sudo" ? "Uses sudo, which may ask for your password" : null),
      "data-op": offer.op,
      "data-doing": able ? name : null,
      onclick: () => act({ ...offer, target }),
    },
    picture && icon(picture),
    label,
  );
}

/** A small button with only a picture, for the rows of a table. `page.act` asks what is needed. */
export function quickButton(page, of, op, words) {
  const name = split(of)[1];
  const doing = `${op} ${name}`;
  return h("button", { class: `tool ${toneOf(op)}`, "aria-label": `${words} ${name}`, title: words, "data-doing": doing, disabled: running.has(doing), onclick: () => page.act(of, op) }, icon(iconOf(op)));
}

const OFF = ["stopped", "failed", "finished"];
const MACHINE = { running: [["shutdown", "Shut down"], ["reboot", "Reboot"]], "shut off": [["start", "Start"]], crashed: [["start", "Start"]] };

/** The buttons at the end of a row: start or stop, restart, and a menu with the rest. A virtual machine is shut down or rebooted. */
export function rowButtons(page, of, state) {
  const [kind, name] = split(of);
  const first = state === "paused" ? ["unpause", "Resume"] : OFF.includes(state) && !(kind === "service" && state === "finished") ? ["start", "Start"] : ["stop", "Stop"];
  const quick = kind === "vm" ? (MACHINE[state] ?? []) : [first, ["restart", "Restart"]];
  return [
    ...quick.map(([verb, words]) => quickButton(page, of, `${kind}.${verb}`, words)),
    h("button", { class: "tool", "aria-label": `More for ${name}`, "aria-haspopup": "menu", title: "More", onclick: (event) => thingMenu(page, of, event.currentTarget) }, icon("more")),
  ];
}

/** What can be opened about a thing: its web page, a terminal in it, its log. */
export function openers(page, of, state) {
  const [kind, name] = split(of);
  const address = launcherOf(page.feed).list.filter((item) => `${item.kind}:${item.of}` === of).flatMap((item) => item.pages).map((one) => addressOf(one)).find(Boolean);
  return [
    address && { name: "Open web UI", icon: "out", to: address, run: () => window.open(address, "_blank", "noopener,noreferrer") },
    kind === "container" && page.server.terminal && page.openTerminal && { name: "Console", icon: "terminal", disabled: !["running", "unhealthy"].includes(state), run: () => page.openTerminal(of) },
    kind === "vm" && page.server.terminal && page.openTerminal && { name: "Console", icon: "terminal", disabled: state !== "running", run: () => page.openTerminal(of) },
    ["container", "service"].includes(kind) && { name: "Logs", icon: "log", run: () => page.openLog(of) },
  ].filter(Boolean);
}

/** Opens the menu of a thing at an element or a place: what can be done now, then what can be opened. */
export async function thingMenu(page, of, at) {
  const { state } = find(page.feed, of) ?? {};
  // The row may be drawn anew while the server answers, so the place is taken now.
  const box = at instanceof Element ? at.getBoundingClientRect() : null;
  let actions = [];
  try {
    if (KIND_NAMES[split(of)[0]]) ({ actions } = await api("GET", `actions?of=${encodeURIComponent(of)}`));
  } catch (error) {
    toast(`${error.message} ${error.hint ?? ""}`);
  }
  const target = split(of)[1];
  const doing = actions
    .filter((offer) => offer.ready !== "later")
    .map((offer) => ({ name: offer.label, icon: iconOf(offer.op), about: offer.ready === "no" ? offer.why : "", disabled: offer.ready === "no", danger: offer.op === "vm.kill", run: () => act({ ...offer, target }) }));
  const more = [...openers(page, of, state), { name: "Details", icon: "info", run: () => page.follow(of) }];
  // Pulling the plug is not beside what is done every day.
  const [usual, harsh] = [false, true].map((is) => doing.filter(({ danger }) => danger === is));
  const groups = [usual, more, harsh].filter((group) => group.length);
  openMenu(box && !at.isConnected ? { x: box.left, y: box.bottom } : at, groups.flatMap((group, i) => (i ? [null, ...group] : group)), { name: target });
}

/** The buttons for one thing: those that make sense now. Says why if the person may do none. */
export function actionBar(offers, target, more = []) {
  const now = offers.filter((offer) => offer.ready !== "later");
  const barred = now.length > 0 && now.every((offer) => offer.ready === "no");
  return h("div", { class: "doing", role: "group", "aria-label": "Actions" }, now.map((offer) => actionButton(offer, target)), more.map((one) => h("button", { class: "button small", disabled: one.disabled, onclick: one.run }, icon(one.icon), one.name)), barred && h("p", { class: "muted" }, `You cannot do this: ${now[0].why}.`));
}
