// The Agents page. This file puts the two sides on screen and says what each button does.
//
//   store.js    what the page knows, and requests to the program
//   side.js     the left side: agents, plan, log, branch, More
//   now.js      the opening view, chat.js the conversation, fresh.js the form for a new agent
//   bar.js      the box to type in
//   windows.js  past chats, models, key, limits, commands
//   words.js    states, times and numbers in words; read.js the text of answers (both tested)
//
// A button has `data-do`, the name of one of the ACTIONS below, and its other data-… values.

import { h, stateMark, toast } from "/dom.js";
import { dashboard } from "/kit.js";
import { makeBar } from "./bar.js";
import { chat, fileView, waiting } from "./chat.js";
import * as form from "./fresh.js";
import { now } from "./now.js";
import { patch } from "./patch.js";
import * as side from "./side.js";
import { act, chosen, closeFile, draw, loadAll, onDraw, openFile, openStep, select, state, take, tell } from "./store.js";
import * as windows from "./windows.js";
import { currentStep, firstNeed, headline, isResting, markOf } from "./words.js";

/** How near the end the chat has to be to follow new text. */
const NEAR = 80;

const part = (tag, more) => h(tag, more);
const parts = {
  head: part("div", { class: "head" }),
  plan: part("div", { class: "plan", tabindex: "0", role: "group", "aria-label": "Plan and log" }),
  branch: part("div", { class: "branch", role: "group", "aria-label": "Branch" }),
  foot: part("div", { class: "under" }),
  top: part("div", { class: "row over" }),
  view: part("div", { class: "view", tabindex: "0" }),
  waiting: part("div", { class: "waiting" }),
};
const step = h("input", { class: "input", maxlength: "90", autocomplete: "off", "aria-label": "New step", placeholder: "Add a step" });
const addStep = h("form", { class: "row addstep", onsubmit: add }, step, h("button", { class: "button small" }, "Add"));
const bar = makeBar({ begin, models: windows.models });
const split = h("div", { class: "between", role: "separator", "aria-orientation": "vertical", "aria-label": "Resize the two sides", tabindex: "0" });
const page = h("div", { class: "agents-page" }, h("section", { class: "left", "aria-label": "Plan and progress" }, parts.head, parts.plan, addStep, parts.branch, parts.foot), split, h("main", { class: "right", "aria-label": "Talk to the agent" }, parts.top, parts.view, parts.waiting, bar.el));

function top(agent) {
  if (state.view === "new" || !agent) return [h("b", {}, "Start an agent"), h("span", { class: "gap" }), side.button("Past chats", "past")];
  const mark = agent.stopping ? "queued" : markOf(agent);
  return [
    h("span", { class: `state ${mark}` }, stateMark(mark)),
    h("b", { "aria-live": "polite" }, headline(agent, Date.now())),
    h("span", { class: "gap" }),
    isResting(agent) && ["paused", "failed"].includes(agent.status) && side.button("Continue", "continue"),
    agent.status === "failed" && side.button("Try again", "again", { title: "Send the last message again" }),
    state.view === "chat" ? [isResting(agent) && side.button("New chat", "new-chat"), side.button("Overview", "view", { "data-view": "now" })] : side.button("Chat", "view", { "data-view": "chat" }),
    side.button(["Past", h("span", { class: "wide" }, "chats")], "past", { "aria-label": "Past chats" }),
  ];
}

function view() {
  if (state.view === "new") return form.fresh();
  if (state.file && !side.narrow.matches) return fileView();
  return state.view === "chat" ? chat() : now();
}

let drawn = "";
function paint() {
  if (!state.loaded) return;
  const agent = chosen();
  const at = Date.now();
  patch(parts.head, side.head());
  patch(parts.plan, side.plan());
  patch(parts.branch, side.branch());
  patch(parts.foot, side.foot(at));
  addStep.hidden = !agent;
  parts.branch.hidden = !agent?.branch;
  const agents = document.getElementById("agents");
  if (agents) agents.value = state.selected;

  // A new view starts at its top, a chat at its end, and a chat follows what is being written
  const place = [state.view, state.selected, state.file?.path, state.view === "chat" && state.chat?.id].join("\n");
  const follow = place !== drawn || parts.view.scrollHeight - parts.view.scrollTop - parts.view.clientHeight < NEAR;
  const kind = state.view === "new" ? "form" : state.file && !side.narrow.matches ? "file" : state.view;
  if (parts.view.dataset.kind !== kind) parts.view.replaceChildren();
  parts.view.dataset.kind = kind;
  patch(parts.top, top(agent));
  patch(parts.view, view());
  patch(parts.waiting, waiting());
  if (kind === "form") form.fill();
  bar.update();
  if (kind === "chat" && follow) parts.view.scrollTop = parts.view.scrollHeight;
  else if (place !== drawn) parts.view.scrollTop = 0;
  drawn = place;
  windows.redrawWindows();
}

async function begin(text) {
  const id = await form.begin(text);
  // The event about it may come after the answer
  if (id && !state.agents.some((agent) => agent.id === id)) {
    const answer = await tell({ get: "agent", id });
    if (answer && !state.agents.some((agent) => agent.id === id)) state.agents.unshift(answer.agent);
  }
  if (id) select(id);
  return id;
}

async function add(event) {
  event.preventDefault();
  const text = step.value.trim();
  if (text && (await act("step-add", { text }))) step.value = "";
}

async function copy(text, button) {
  const words = button.textContent;
  let done = true;
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // A sandboxed page may not use the clipboard directly, but it may copy a selection
    const from = h("textarea", { class: "unseen" });
    from.value = text;
    button.after(from);
    from.select();
    done = document.execCommand("copy");
    from.remove();
    button.focus();
  }
  button.textContent = done ? "Copied" : "Could not copy";
  setTimeout(() => (button.textContent = words), 1500);
}

const quoted = (path) => (/^[\w./-]+$/.test(path) ? path : `'${path.replaceAll("'", "'\\''")}'`);
const need = () => firstNeed(chosen());
const answer = (more) => {
  const { ask, index } = need();
  state.ticked.clear();
  return act("answer", { ask: ask.id, question: index, ...more });
};

/** What the buttons do. Each gets the button's data and the button. */
const ACTIONS = {
  pick: ({ id }) => select(id),
  view: ({ view }) => ((state.view = view), (state.file = null), draw()),
  menu: () => ((state.menu = !state.menu), draw()),

  step: ({ id }) => {
    const open = state.opened.get(state.selected) ?? currentStep(chosen())?.id;
    if (state.file?.step === id) state.file = null;
    openStep(open === id ? "" : id);
  },
  "show-step": ({ id }) => {
    openStep(id);
    setTimeout(() => parts.plan.querySelector(`[data-key="${CSS.escape(id)}"]`)?.scrollIntoView({ block: "nearest" }), 30);
  },
  move: ({ id, how }) => act("step-move", { step: id, how }),
  skip: ({ id, on }) => act("step-skip", { step: id, on: on === "1" }),
  file: ({ path, id }) => {
    if (state.file?.path === path && state.file.step === id) return closeFile();
    state.opened.set(state.selected, id);
    openFile(path, id);
  },
  unfile: closeFile,
  change: ({ path }) => bar.write(`In ${path}: `),
  "log-all": async () => {
    const agent = state.selected;
    const answer = await tell({ get: "log", id: agent });
    if (answer) state.log = { agent, lines: answer.log };
    draw();
  },
  "log-less": () => ((state.log = null), draw()),

  checkout: (_, button) => {
    const { repo, name, merged } = chosen().branch;
    // Git lets a branch be checked out in one place only, and the agent's copy is one
    copy(`git -C ${quoted(repo)} switch ${merged ? "" : "--detach "}${name}`, button);
  },
  sure: () => ((state.sure = true), draw()),
  unsure: () => ((state.sure = false), draw()),
  merge: async () => {
    state.sure = false;
    draw();
    const { base } = chosen().branch;
    const answer = await act("merge");
    if (answer) toast(answer.conflicts.length ? "Nothing was merged. Some files were changed on both sides." : `Merged into ${base}.`);
  },
  conflict: () => {
    const { base, conflicts } = chosen().branch;
    bar.write(`Merge ${base} into your branch and solve the conflicts in ${conflicts.join(", ")}.`);
  },

  suggest: async ({ text }) => {
    if (await act("send", { text })) state.view = "chat";
    draw();
  },
  option: ({ text }) => answer({ text }),
  tick: ({ text }) => (state.ticked.delete(text) || state.ticked.add(text), draw()),
  ticked: () => answer({ text: [...state.ticked].join(", ") }),
  "send-now": () => answer({ all: true }),
  allow: () => act("allow", { ask: need().ask.id, how: "once" }),
  "allow-always": () => act("allow", { ask: need().ask.id, how: "always" }),
  refuse: () => windows.refuse(need().ask.id),

  continue: () => act("continue"),
  again: () => act("again"),
  "new-chat": () => act("new-chat"),
  clear: () => act("clear"),
  unqueue: ({ id }) => act("unqueue", { item: id }),
  "copy-code": (_, button) => copy(button.closest(".code").querySelector("pre").textContent, button),
  trust: async ({ folder, on }) => {
    await tell({ do: "trust", folder, on: on === "1" });
    form.look();
  },
  "model-remove": ({ name }) => tell({ do: "model-remove", name }),

  past: windows.pastChats,
  rename: windows.rename,
  limits: windows.limits,
  remove: windows.remove,
  key: windows.key,
  models: windows.models,
  commands: windows.commands,
};

addEventListener("click", (event) => {
  const el = event.target.closest?.("[data-do]");
  const inMenu = event.target.closest?.(".menu, [data-do=menu]");
  if (state.menu && (!inMenu || el?.role === "menuitem")) {
    state.menu = false;
    draw();
  }
  if (el && !el.disabled) ACTIONS[el.dataset.do](el.dataset, el);
});
addEventListener("change", (event) => event.target.id === "agents" && select(event.target.value));
parts.view.addEventListener("input", (event) => form.typed(event.target));
addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || document.querySelector("dialog[open]")) return;
  if (state.menu) state.menu = false;
  else if (state.file) state.file = null;
  else return;
  draw();
});
side.narrow.addEventListener("change", draw);

// The line between the sides: drag it, use the arrow keys, or press twice for the first width
let width = 34;
function resize(percent) {
  width = Math.min(60, Math.max(22, percent));
  page.style.setProperty("--left", `${width}%`);
}
split.addEventListener("pointerdown", (event) => (split.setPointerCapture(event.pointerId), event.preventDefault()));
split.addEventListener("pointermove", (event) => split.hasPointerCapture(event.pointerId) && resize((event.clientX / page.clientWidth) * 100));
split.addEventListener("dblclick", () => resize(34));
split.addEventListener("keydown", (event) => {
  const by = { ArrowLeft: -2, ArrowRight: 2 }[event.key];
  if (by) resize(width + by);
});

async function start() {
  await dashboard.start;
  document.getElementById("app").append(page);
  onDraw(paint);
  dashboard.events(take);
  while (!(await loadAll())) await new Promise((again) => setTimeout(again, 3000));
  form.look();
  dashboard.opened((id) => select(id));
  // Times go on, and an agent can become quiet without anything happening
  setInterval(() => innerWidth && draw(), 5000);
}
start();
