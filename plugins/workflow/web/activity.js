// The lower tile at the side: suggestions, loose ends, the log of a run, and commands.

import { dashboard } from "/kit.js";
import { h } from "/dom.js";
import { showCard } from "./canvas.js";
import { icon } from "./icons.js";
import { find, isOver, when } from "./model.js";
import { button, tabs } from "./parts.js";
import { app, draft, save, select, showRun } from "./state.js";

const RUN_STATES = { queued: "waiting its turn", running: "running", needs_you: "needs you", done: "done", failed: "failed", stopped: "stopped" };
let tab = "insights";
const head = h("div", { class: "tabs-line" });
const pane = h("div", { class: "pane" });
export const activity = h("section", { class: "wf-box", "aria-label": "Activity" }, h("header", {}, head), pane);
/** Suggestions and loose ends that were put aside, until the page is loaded again. */
const aside = new Set();

const kept = (name) => !aside.has(`${app.file?.id} ${name}`);
const putAside = (name) => (aside.add(`${app.file?.id} ${name}`), drawActivity());

export function showTab(name) {
  tab = name;
  drawActivity();
}

async function applyFix(fix) {
  const changed = await draft({ fix });
  if (changed.length) {
    select(changed);
    showCard(changed[0]);
  }
}

function insights() {
  const suggestions = app.advice.suggestions.filter(({ fix }) => kept(fix));
  const row = ({ fix, problem, why, would }) =>
    h("article", { class: "insight" }, icon("alert"), h("div", {}, h("h3", {}, problem), h("p", { class: "muted" }, why), button(would, "plus", () => applyFix(fix))), button("", "x", () => putAside(fix), "quiet", "Put aside"));
  const { good } = app.advice;
  const none = app.flow?.cards.length ? "No suggestions." : "Suggestions appear once there are cards.";
  return [
    suggestions.length ? suggestions.map(row) : h("p", { class: "muted" }, none),
    good.length ? h("details", { class: "patterns" }, h("summary", {}, `${good.length} good ${good.length === 1 ? "pattern" : "patterns"} found`), h("ul", {}, good.map((text) => h("li", {}, icon("check"), text)))) : null,
  ];
}

const looseEnds = () =>
  app.advice.loose_ends
    .map(({ problem, cards }) => ({ problem, cards: cards.filter((id) => kept(`${problem} ${id}`) && app.flow && find(app.flow, id)) }))
    .filter(({ cards }) => cards.length);

function notes() {
  const ends = looseEnds();
  if (!ends.length) return [h("p", { class: "muted" }, "No loose ends.")];
  return ends.map(({ problem, cards }) => {
    const row = (id) => {
      const { name } = find(app.flow, id);
      return h("li", {}, h("button", { class: "link", onclick: () => (select([id]), showCard(id)) }, name), button("", "x", () => putAside(`${problem} ${id}`), "quiet", `Put aside: ${name}`));
    };
    return h("section", { class: "part-of" }, h("h3", {}, problem, h("em", {}, String(cards.length))), h("ul", { class: "rows" }, cards.map(row)));
  });
}

function log() {
  const runs = app.file?.runs ?? [];
  const { run } = app;
  if (!run && !runs.length) return [h("p", { class: "muted" }, "It has not run yet. Each step writes a line here.")];
  const all = run && !runs.some(({ id }) => id === run.id) ? [run, ...runs] : runs;
  const pick = h("select", { class: "input", "aria-label": "Which run", onchange: () => showRun(Number(pick.value)) }, run ? null : h("option", { value: "" }, "Choose a run"), all.map(({ id, by, started, state }) => h("option", { value: id }, `${when(started)} by ${by}, ${RUN_STATES[id === run?.id ? run.state : state]}`)));
  pick.value = run?.id ?? "";
  if (!run) return [pick];
  const lines = run.log.map(({ at, level, text }) => h("div", { class: level }, h("time", {}, new Date(at).toLocaleTimeString("en-GB")), h("span", {}, text)));
  return [pick, h("div", { class: "wf-log", role: "log", tabindex: 0, "aria-live": isOver(run) ? "off" : "polite" }, lines)];
}

/* ---- Commands ---- */

const said = h("pre", { class: "said", role: "log", "aria-live": "polite", tabindex: 0 }, "Send help to see every command. Answers are JSON, the same that agents get.");
const box = h("textarea", { class: "input code-box", rows: 2, spellcheck: "false", autocapitalize: "off", "aria-label": "Command", placeholder: "cards", onkeydown: sendKey });
const history = [];
let back = 0;

function sendKey(event) {
  if (event.key === "Enter" && !event.shiftKey) {
    event.preventDefault();
    send();
  } else if (event.key === "ArrowUp" && !box.value.includes("\n") && back < history.length) box.value = history.at(-++back);
  else if (event.key === "ArrowDown" && back > 0) box.value = --back ? history.at(-back) : "";
}

async function send() {
  const text = box.value.trim();
  if (!text) return;
  history.push(text);
  back = 0;
  box.value = "";
  await save();
  const name = text.split(/[\s,]/, 1)[0].toLowerCase();
  const open = app.file?.id ?? undefined;
  const changes = app.commands.find((command) => command.use.split(/[\s,]/, 1)[0] === name)?.changes;
  const request = changes ? { do: "command", id: name, text, open } : { command: { text, open } };
  let answer;
  try {
    answer = await dashboard.ask(request);
  } catch (error) {
    ({ answer } = error);
  }
  const bad = answer.ok === false;
  said.append(h("b", {}, `\n\n> ${text}\n`), h("span", { class: bad ? "bad" : "" }, JSON.stringify(answer, null, 2)));
  while (said.childNodes.length > 100) said.firstChild.remove();
  said.scrollTop = said.scrollHeight;
}

const commands = () => [said, h("div", { class: "send" }, box, button("Send", null, send, "main"))];

const PANES = { insights, notes, log, commands };

let shown = "";
export function drawActivity() {
  const loose = looseEnds().reduce((sum, { cards }) => sum + cards.length, 0);
  const list = [["insights", "Insights", app.advice.suggestions.filter(({ fix }) => kept(fix)).length], ["notes", "Notes", loose], ["log", "Run log"], ["commands", "Commands"]];
  tabs(head, list, tab, showTab);
  if (tab === "commands" && shown === "commands") return;
  // Only follow the log if its end was in view, so that nobody loses the line they read
  const old = pane.querySelector(".wf-log");
  const [top, atEnd] = [old?.scrollTop ?? 0, !old || old.scrollHeight - old.scrollTop - old.clientHeight < 30];
  const from = pane.scrollTop;
  pane.replaceChildren(...PANES[tab]().flat().filter(Boolean));
  if (shown === tab) pane.scrollTop = from;
  shown = tab;
  const now = pane.querySelector(".wf-log");
  if (now) now.scrollTop = atEnd ? now.scrollHeight : top;
}
