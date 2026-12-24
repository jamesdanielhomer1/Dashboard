// The Blender page. This file puts the parts on screen and says what each button does.
//
//   store.js     what the page knows, and requests to the program
//   viewport.js  the view with its buttons and frames; viewer.js draws it, model.js and math.js
//                know where things are (both tested)
//   cards.js     the four figures at the top
//   objects.js   the side Objects; work.js the sides Render, Queue and Settings
//   bottom.js    script, log and commands
//   words.js     states, times and colours in words (tested); parts.js and signs.js small parts
//
// A button has `data-do`, the name of one of the ACTIONS below. A field has `data-change`, one
// of the CHANGES, for when it was changed, or `data-input`, one of the INPUTS, for each letter.

import { ask, askText, h, toast } from "/dom.js";
import { dashboard } from "/kit.js";
import * as bottom from "./bottom.js";
import { cards } from "./cards.js";
import { withDraft } from "./model.js";
import { objects } from "./objects.js";
import { tabs } from "./parts.js";
import { patch } from "./patch.js";
import { added, choose, draw, edit, inWords, isChanging, jobOf, loadAll, loadLog, loadPicture, loadScene, object, onDraw, scene, state, take, tell } from "./store.js";
import * as view from "./viewport.js";
import { chosenOptions, queue, render, settings } from "./work.js";
import { fromHex, readFrames } from "./words.js";

const parts = {
  notice: h("div", { class: "bl-notice", role: "status" }),
  cards: h("div", { class: "bl-cards" }),
  time: h("div", { class: "bl-time" }),
  under: h("div", {}),
  tabs: h("div", {}),
  side: h("div", { class: "bl-inside", tabindex: "0", role: "group", "aria-label": "Details" }),
};
const page = h(
  "div",
  { class: "bl-page" },
  parts.notice,
  parts.cards,
  h("div", { class: "bl-stage" }, view.el, parts.time),
  h("section", { class: "bl-bottom", "aria-label": "Script, log and commands" }, parts.under, Object.values(bottom.panes)),
  h("section", { class: "bl-side", "aria-label": "Objects, render, queue and settings" }, parts.tabs, parts.side),
);

const SIDES = { objects, render, queue, settings };

function notice() {
  const { ability, lost, loaded } = state;
  if (lost) return "Connection lost, trying again";
  if (loaded && ability.problem) return ability.problem;
  return null;
}

/** Scrolls the list to the object that was chosen, for example in the view, but not the page. */
let seen = null;
function showChosen() {
  const list = parts.side.querySelector(".bl-list");
  const line = list?.querySelector('[aria-pressed="true"]')?.parentElement;
  if (!line) return;
  const [box, own] = [list.getBoundingClientRect(), line.getBoundingClientRect()];
  if (own.top < box.top) list.scrollTop -= box.top - own.top;
  if (own.bottom > box.bottom) list.scrollTop += own.bottom - box.bottom;
}

function paint() {
  const now = Date.now();
  const words = notice();
  parts.notice.hidden = !words;
  patch(parts.notice, words);
  patch(parts.cards, cards(now));
  patch(view.top, view.tools());
  const nothing = view.nothing();
  view.empty.hidden = !nothing;
  patch(view.empty, nothing);
  patch(parts.time, view.timeline());
  view.show();
  const busy = state.jobs.filter((job) => ["asking", "queued", "running"].includes(job.status)).length;
  patch(parts.tabs, tabs("side", "Details", [["objects", "Objects"], ["render", "Render"], ["queue", "Queue", busy], ["settings", "Settings"]], state.side));
  if (parts.side.dataset.side !== state.side) parts.side.replaceChildren();
  parts.side.dataset.side = state.side;
  if (state.loaded) patch(parts.side, SIDES[state.side](now));
  patch(parts.under, tabs("bottom", "Work", [["script", "Script"], ["log", "Log"], ["commands", "Commands"]], state.bottom));
  for (const [name, pane] of Object.entries(bottom.panes)) pane.hidden = name !== state.bottom;
  bottom.draw(patch);
  if (seen !== state.chosen) {
    seen = state.chosen;
    showChosen();
  }
}

/** Asks for something about a job. The number goes as text, as the action log wants it. */
const about = (what) => ({ id }) => tell({ do: what, id: String(id) });

/** Keeps what was refused beside the field that it is about. */
async function tellForm(request, field = null) {
  state.wrong = null;
  try {
    return await dashboard.ask(request);
  } catch (error) {
    state.wrong = { field: field ?? error.field, text: inWords(error) };
    draw();
    return null;
  }
}

async function newProject() {
  const name = await askText("New project", "Name", "", "Make it");
  if (!name) return;
  const answer = await tell({ do: "new", id: name });
  if (answer) {
    added(answer.job);
    // It is chosen once it is there
    toast(`Blender makes ${name}.`);
    wanted = name;
  }
}
let wanted = null;

async function startRender() {
  const { form } = state;
  const { width, height, ...rest } = chosenOptions();
  const { frames } = scene();
  const some = form.which === "some" ? readFrames(form.frames) : form.which === "all" ? [frames.start, Math.max(frames.start, frames.end)] : [state.frame, state.frame];
  if (!some) {
    state.wrong = { field: "frames", text: "Write one frame, such as 5, or the first and the last, such as 1-48." };
    return draw();
  }
  // Only what differs, so that the project's own settings stay in charge
  const options = Object.fromEntries(Object.entries(rest).filter(([name]) => name in form));
  if ("width" in form || "height" in form) options.size = [width, height];
  const answer = await tellForm({ do: "render", id: state.project, frames: some, options });
  if (!answer) return;
  added(answer.job);
  state.side = "queue";
  draw();
}

async function run() {
  const answer = await tell({ do: "script", id: state.project, script: bottom.code.value });
  if (!answer) return;
  state.mistake = { id: answer.job.id, line: null, error: null };
  added(answer.job);
  draw();
}

async function command() {
  const text = bottom.command.value.trim();
  if (!text) return bottom.command.focus();
  await say(text);
  bottom.command.value = "";
}

async function say(text) {
  let entry;
  try {
    const { ok: _, ...answer } = await dashboard.ask({ do: "command", text });
    entry = { text, answer: JSON.stringify(answer, null, 2) };
  } catch (error) {
    entry = { text, answer: JSON.stringify(error.answer, null, 2), bad: true };
  }
  state.said.push(entry);
  draw();
  setTimeout(() => (bottom.said.scrollTop = bottom.said.lastChild?.offsetTop - bottom.said.offsetTop), 20);
}

async function read({ id }) {
  const answer = await tell({ get: "job", id: String(id) });
  if (!answer) return;
  bottom.put(String(answer.job.content));
  state.bottom = "script";
  draw();
}

async function remove({ id }) {
  const job = jobOf(Number(id));
  let pictures = false;
  if (job?.pictures) {
    const answer = await ask(`Remove job ${id}`, "Its pictures are files in the projects folder. They can stay there.", [["Cancel", null], ["Delete the pictures too", "all", "danger"], ["Keep the pictures", "keep", "main"]]);
    if (!answer) return;
    pictures = answer === "all";
  }
  tell({ do: "remove", id: String(id), pictures });
}

async function step(what) {
  const answer = await tell({ do: what, id: state.project });
  if (answer) loadScene();
}

const chosen = (change) => () => state.chosen && edit({ change, object: state.chosen });

/** What the buttons do. Each gets the button's data. */
const ACTIONS = {
  "new-project": newProject,
  mode: ({ value }) => {
    Object.assign(state, { mode: value, playing: false });
    if (value === "render") loadPicture();
    draw();
  },
  tool: ({ value }) => ((state.tool = value), draw()),
  wire: () => ((state.wire = !state.wire), draw()),
  through: () => ((state.through = !state.through), draw()),
  "camera-here": () => view.cameraHere(),
  undo: () => step("undo"),
  redo: () => step("redo"),
  open: async () => {
    state.trouble = null;
    draw();
    await tell({ do: "open", id: state.project });
    loadScene();
  },
  play: view.play,
  side: ({ side }) => ((state.side = side), draw()),
  bottom: ({ bottom: name }) => {
    state.bottom = name;
    const newest = state.jobs.at(-1);
    if (name === "log" && (state.log || newest)) loadLog(state.log?.id ?? newest.id);
    draw();
  },

  select: ({ name }) => ((state.chosen = name === state.chosen ? null : name), draw()),
  hide: ({ name }) => {
    const one = scene()?.objects.find((o) => o.name === name);
    if (one) edit({ change: "set", object: name, hidden: !withDraft(one, state.drafts).hidden });
  },
  "use-camera": chosen("use-camera"),
  "clear-keys": chosen("clear-keys"),
  duplicate: chosen("duplicate"),
  delete: chosen("delete"),
  key: () => state.chosen && edit({ change: "key", object: state.chosen, frame: state.frame }),

  render: startRender,
  "form-reset": () => ((state.form = { which: state.form.which, frames: state.form.frames }), (state.wrong = null), draw()),
  pictures: ({ id }) => {
    const job = jobOf(Number(id));
    if (!job) return;
    if (job.project !== state.project) choose(job.project);
    Object.assign(state, { render: job.id, mode: "render", playing: false });
    loadPicture();
    draw();
  },
  log: ({ id }) => {
    state.bottom = "log";
    loadLog(Number(id));
    draw();
  },
  read,
  allow: about("allow"),
  decline: about("decline"),
  first: about("first"),
  cancel: about("cancel"),
  again: about("again"),
  remove,

  check: () => tell({ do: "check" }),
  "as-text": () => (Object.assign(state, { asText: !state.asText, draft: null, wrong: null }), draw()),
  "save-text": async () => {
    const { text } = state.settings;
    const answer = await tellForm({ do: "settings", text: state.draft ?? text, before: text }, "settings");
    if (answer) Object.assign(state, { settings: { ...state.settings, ...answer }, draft: null });
    draw();
  },

  run,
  command,
  help: () => say("help"),
};

const amount = (field) => (field.value.trim() === "" || !Number.isFinite(field.valueAsNumber ?? Number(field.value)) ? null : Number(field.value));

/** What a changed field does. Each gets the field's data and the field. */
const CHANGES = {
  project: (_, { value }) => choose(value),
  frame: (_, field) => amount(field) !== null && view.goTo(Math.max(0, Math.round(amount(field)))),
  add: (_, field) => {
    const { value } = field;
    field.value = "";
    if (value) edit({ change: "add", shape: value });
  },
  value: ({ name, at, of }, field) => {
    const one = scene()?.objects.find((o) => o.name === of);
    const n = amount(field);
    if (!one || n === null) return draw();
    if (at === undefined) return edit({ change: "set", object: of, [name]: n });
    const values = [...withDraft(one, state.drafts)[name]];
    values[Number(at)] = n;
    edit({ change: "set", object: of, [name]: values });
  },
  rename: ({ of }, { value }) => {
    if (!value.trim() || value.trim() === of) return draw();
    state.chosen = value.trim();
    edit({ change: "set", object: of, rename: value.trim() });
  },
  material: ({ of }, { value }) => edit({ change: "set", object: of, material: value || null }),
  color: ({ of }, { value }) => edit({ change: "set", object: of, color: fromHex(value) }),

  form: ({ name }, field) => {
    const value = field.type === "checkbox" ? field.checked : field.type === "number" ? amount(field) : field.value;
    if (value === null) delete state.form[name];
    else state.form[name] = value;
    state.wrong = null;
    draw();
  },
  pause: (_, { checked }) => tell({ do: "pause", on: checked }),
  setting: async ({ name }, field) => {
    const value = field.type === "checkbox" ? field.checked : field.type === "number" ? amount(field) : field.value;
    const set = name.split(".").reduceRight((inner, key) => ({ [key]: inner }), value);
    const answer = await tellForm({ do: "settings", set }, "settings");
    if (answer) state.settings = { ...state.settings, ...answer };
    draw();
  },
  start: (_, field) => {
    bottom.start(field.value);
    field.value = "";
  },
  log: (_, { value }) => loadLog(Number(value)),
};

/** What a field does with each letter or step. */
const INPUTS = {
  find: (field) => ((state.find = field.value), draw()),
  frame: (field) => view.goTo(Number(field.value)),
  yaml: (field) => (state.draft = field.value),
};

page.addEventListener("click", (event) => {
  const el = event.target.closest("[data-do]");
  if (el && !el.disabled) ACTIONS[el.dataset.do]?.(el.dataset, el);
});
page.addEventListener("change", ({ target }) => CHANGES[target.dataset.change]?.(target.dataset, target));
page.addEventListener("input", ({ target }) => INPUTS[target.dataset.input]?.(target));
page.addEventListener("keydown", (event) => {
  if (event.target === bottom.code && (event.ctrlKey || event.metaKey) && event.key === "Enter") run();
  else if (event.target === bottom.command && event.key === "Enter" && !event.shiftKey) command();
  else if (event.key === "Enter" && event.target.matches("input[data-change]")) return event.target.blur();
  else return;
  event.preventDefault();
});
addEventListener("keydown", (event) => {
  if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "z" || event.target.closest?.("input, textarea, dialog")) return;
  event.preventDefault();
  if (state.project && !isChanging()) step(event.shiftKey ? "redo" : "undo");
});

onDraw(paint);
document.getElementById("app").append(page);
paint();
// Times on screen go on while something runs
setInterval(() => state.jobs.some((job) => job.status === "running") && draw(), 1000);

await dashboard.start;
dashboard.events((event) => {
  take(event);
  if (wanted && state.projects.some((one) => one.name === wanted)) {
    choose(wanted);
    wanted = null;
  }
});
dashboard.opened((what) => {
  const show = async () => {
    if (!state.loaded && !(await loadAll())) return;
    const job = jobOf(Number(what));
    if (!job) return;
    if (state.projects.some((one) => one.name === job.project)) choose(job.project);
    state.side = "queue";
    draw();
  };
  show();
});
if (!state.loaded) await loadAll();
