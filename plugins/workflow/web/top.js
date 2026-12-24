// The line above the canvas: workflow tabs, search, Run, YAML and the menu.

import { ask, askText, h, openDialog } from "/dom.js";
import { group, showCard } from "./canvas.js";
import { icon, typeIcon } from "./icons.js";
import { menuBelow } from "./menu.js";
import { isOver, waitsFor } from "./model.js";
import { button } from "./parts.js";
import { app, create, open, redo, removeFile, runDo, save, select, titleOf, undo } from "./state.js";
import { toggleYaml } from "./yaml.js";

const files = h("nav", { class: "files", "aria-label": "Workflows" });
const search = h("input", { class: "input", type: "search", placeholder: "Search cards", "aria-label": "Search cards", autocomplete: "off", role: "combobox", "aria-expanded": "false", "aria-controls": "hits" });
const hits = h("ul", { class: "hits", id: "hits", role: "listbox", hidden: true });
const buttons = h("div", { class: "buttons" });
export const top = h("header", { class: "top-line" }, files, h("div", { class: "wf-search", role: "search" }, icon("search"), search, h("kbd", {}, "/"), hits), buttons);

/* ---- Search ---- */

let found = [];
let at = 0;

function look() {
  const text = search.value.trim().toLowerCase();
  const cards = app.flow?.cards ?? [];
  found = text ? cards.filter((card) => `${card.name} ${card.description ?? ""} ${app.types.get(card.type).label}`.toLowerCase().includes(text)).slice(0, 12) : [];
  at = 0;
  drawHits();
}

function drawHits() {
  const open = search.value.trim() !== "" && document.activeElement === search;
  hits.hidden = !open;
  search.setAttribute("aria-expanded", open);
  const row = (card, i) => h("li", { role: "option", "aria-selected": String(i === at), onpointerdown: (event) => (event.preventDefault(), choose(card)) }, h("span", { class: `mark ${app.types.get(card.type).kind}` }, typeIcon(app.types.get(card.type))), titleOf(card));
  hits.replaceChildren(...(found.length ? found.map(row) : [h("li", { class: "muted" }, "No card has that name.")]));
}

function choose(card) {
  if (!card) return;
  search.value = "";
  search.blur();
  select([card.id]);
  showCard(card.id);
}

search.addEventListener("input", look);
search.addEventListener("focus", look);
search.addEventListener("blur", drawHits);
search.addEventListener("keydown", (event) => {
  const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
  if (step && found.length) {
    at = (at + step + found.length) % found.length;
    drawHits();
  } else if (event.key === "Enter") choose(found[at]);
  else if (event.key === "Escape") {
    search.value = "";
    search.blur();
  } else return;
  event.preventDefault();
});
export const startSearch = () => search.focus();

/* ---- Run ---- */

export async function run() {
  if (!app.flow) return;
  // What stands in the way is only known for what is saved
  await save();
  if (app.unsaved) return;
  if (app.obstacles.length) return explain();
  await runDo("run");
}

function explain() {
  const row = ({ card, problem }, close) => h("li", {}, h("button", { class: "link", onclick: () => (close(), select([card]), showCard(card)) }, problem));
  openDialog("This workflow cannot run yet", (close) => [h("p", { class: "muted" }, "Choose a line to go to the card."), h("ul", { class: "rows" }, app.obstacles.map((one) => row(one, close)))]);
}

export async function stop() {
  const working = Object.values(app.run.steps).some((step) => step.state === "running");
  const sure = !working || (await ask("Stop this run?", "The step that is working now is ended. Nothing after it starts.", [["Go on", false], ["Stop the run", true, "danger"]]));
  if (sure && app.run && !isOver(app.run)) await runDo("stop");
}

/* ---- The menu ---- */

const KEYS = [["/", "Search cards"], ["A", "Add a card"], ["Y", "YAML"], ["F", "Show everything"], ["T", "Line up the cards"], ["G", "Put the chosen cards in a group"], ["Ctrl D", "Duplicate"], ["Ctrl C, Ctrl V", "Copy and paste cards"], ["Del", "Delete"], ["Arrow keys", "Move the chosen cards"], ["Shift and drag", "Choose several cards"], ["Ctrl and wheel", "Zoom"], ["Ctrl Z, Ctrl Shift Z", "Undo and redo"], ["Esc", "Close, or choose nothing"]];
export const showKeys = () => openDialog("Keys", () => h("dl", { class: "keys" }, KEYS.flatMap(([key, does]) => [h("dt", {}, h("kbd", {}, key)), h("dd", {}, does)])));

async function makeNew() {
  const name = await askText("New workflow", "Name", "", "Make it");
  if (name) await create(name);
}

async function removeThis() {
  const name = app.flow?.name ?? app.file.name;
  const words = "Its file moves to ~/.local/state/mainlib/deleted/workflows, so you can put it back. A schedule or alert in it is turned off.";
  if (await ask(`Delete ${name}?`, words, [["Keep it", false], ["Delete it", true, "danger"]])) await removeFile();
}

function menu(event) {
  menuBelow(event.currentTarget, "Workflow", [
    { label: "New workflow", icon: icon("plus"), act: makeNew },
    { label: "Put the chosen cards in a group", icon: icon("group"), key: "G", act: group },
    { label: "Undo", icon: icon("undo"), key: "Ctrl Z", act: undo },
    { label: "Redo", icon: icon("redo"), key: "Ctrl Shift Z", act: redo },
    { label: "Keys", icon: icon("keys"), key: "?", act: showKeys },
    null,
    { label: "Delete this workflow", icon: icon("trash"), danger: true, act: removeThis },
  ]);
}

/* ---- Drawing ---- */

export function drawTop(side, toggleSide) {
  const list = [...app.files];
  if (app.file && !app.file.id) list.push({ id: null, name: app.flow?.name ?? "New", run: null });
  const tab = ({ id, name, run }) => {
    const here = id === app.file?.id;
    const words = here && app.flow ? app.flow.name : name;
    const state = run === "needs_you" ? h("span", { class: "dot needs", title: "Needs you" }) : run ? h("span", { class: "dot", title: "Running" }) : null;
    return h("button", { "aria-current": here ? "true" : null, onclick: () => here || open(id) }, words, state);
  };
  const focused = [...files.children].indexOf(document.activeElement);
  files.replaceChildren(...list.map(tab), button("", "plus", makeNew, "quiet", "New workflow"));
  if (focused >= 0) files.children[focused]?.focus();
  const current = `${app.file?.id} ${list.length}`;
  if (files.dataset.at !== current) files.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  files.dataset.at = current;

  const going = app.run && !isOver(app.run);
  const again = [...buttons.children].indexOf(document.activeElement);
  const main = going ? button("Stop", "stop", stop, waitsFor(app.run).length ? "" : "danger") : button("Run", "play", run, "main");
  main.disabled = !app.flow || !app.flow.cards.length;
  const yaml = button("YAML", "code", toggleYaml, "yaml-button");
  yaml.title = "YAML";
  yaml.setAttribute("aria-label", "YAML");
  yaml.setAttribute("aria-pressed", document.body.classList.contains("with-yaml"));
  const more = button("", "more", menu, "", "Workflow menu");
  more.setAttribute("aria-haspopup", "menu");
  const panel = button("", "panel", toggleSide, "", "Details");
  panel.setAttribute("aria-pressed", side);
  buttons.replaceChildren(main, yaml, more, panel);
  if (again >= 0) buttons.children[again]?.focus();
}
