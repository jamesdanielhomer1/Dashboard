// What the page knows and does: the open workflow, its runs, saving, and undo. The parts of the
// page draw from `app` and change it only through the functions here.

import { dashboard } from "/kit.js";
import { toast } from "/dom.js";
import { clearMarks, find, isOver } from "./model.js";

const SAVE_AFTER = 500;
const LOOK_AGAIN = 5000;
const MOST_UNDO = 100;
const NOTHING = { suggestions: [], loose_ends: [], good: [] };

export const app = {
  user: "",
  types: new Map(),
  controls: [],
  directions: [],
  days: [],
  commands: [],
  /** Every workflow: { id, name, run }. */
  files: [],
  /** The open one: { id, version, text, runs, on, problem }. No id yet if it is new. */
  file: null,
  /** Its content, with everything that is not saved yet. Null if the file has a mistake. */
  flow: null,
  advice: NOTHING,
  obstacles: [],
  order: [],
  /** The run on the canvas, or null. */
  run: null,
  selected: new Set(),
  /** The chosen line, { from, to }, or null. */
  line: null,
  /** Why the last change is not saved, or an empty text. */
  unsaved: "",
  lost: false,
};

let drawAll = () => {};
/** A card without a name goes by its type. */
export const titleOf = (card) => card.name || (app.types.get(card.type)?.label ?? card.type);

export const onChange = (draw) => (drawAll = draw);
export const redraw = () => drawAll();

/** Asks, and shows the reason if that did not work. Gives null then. */
export async function tryTo(request) {
  try {
    return await dashboard.ask(request);
  } catch (error) {
    toast([error.message, error.hint].filter(Boolean).join(" "));
    return null;
  }
}

/* ---- Undo ---- */

let past = [];
let future = [];
let lastKey = null;

export const canUndo = () => past.length > 0;
export const canRedo = () => future.length > 0;

function remember(flow, key) {
  if (key === null || key !== lastKey) past = [...past.slice(1 - MOST_UNDO), flow];
  lastKey = key;
  future = [];
}

/** Changes the workflow with `how(flow)`. Changes with the same `key` are undone together. */
export function change(how, key = null) {
  if (!app.flow) return;
  const old = structuredClone(app.flow);
  how(app.flow);
  clearMarks(old, app.flow);
  if (JSON.stringify(old) === JSON.stringify(app.flow)) return;
  remember(old, key);
  typedOnly = false;
  changed();
}

function step(from, to) {
  const flow = from.pop();
  if (!flow) return;
  if (app.flow) to.push(app.flow);
  app.flow = flow;
  lastKey = null;
  typedOnly = false;
  changed();
}
export const undo = () => step(past, future);
export const redo = () => step(future, past);

export function select(ids, add = false) {
  if (!add) app.selected.clear();
  for (const id of ids) app.selected.has(id) ? app.selected.delete(id) : app.selected.add(id);
  app.line = null;
  lastKey = null;
  redraw();
}

export function selectLine(line) {
  app.selected.clear();
  app.line = line;
  redraw();
}

/* ---- Saving ---- */

let dirty = false;
/** Whether the text is what the person typed, so that nothing has to be written into it. */
let typedOnly = false;
let timer;
let saving = null;

function changed() {
  dirty = true;
  if (app.flow) {
    app.selected = new Set([...app.selected].filter((id) => find(app.flow, id)));
    if (app.line && !find(app.flow, app.line.from)?.to?.includes(app.line.to)) app.line = null;
  }
  clearTimeout(timer);
  timer = setTimeout(save, SAVE_AFTER);
  redraw();
}

/** Saves what is not saved yet. Resolves when nothing is left to save, or it failed. */
export async function save() {
  clearTimeout(timer);
  if (saving) await saving;
  if (!dirty || !app.file || !app.flow) return;
  saving = saveNow();
  await saving;
  saving = null;
}

async function saveNow() {
  const { file } = app;
  dirty = false;
  const content = typedOnly ? { text: file.text } : { text: file.text, workflow: structuredClone(app.flow) };
  const request = file.id ? { do: "save", id: file.id, version: file.version, ...content } : { do: "create", ...content };
  try {
    const view = await dashboard.ask(request);
    if (app.file !== file) return;
    app.unsaved = "";
    take(view, dirty);
    noteName();
  } catch (error) {
    if (app.file !== file) return;
    if (error.field === "version") return await theirs(file.id);
    // What was not saved goes with the next change
    app.unsaved = [error.message, error.hint].filter(Boolean).join(" ");
    dirty = true;
  }
  redraw();
}

/** Someone else saved first. Theirs is on disk, so it is shown, and Undo brings back ours. */
async function theirs(id) {
  const mine = app.flow;
  dirty = false;
  await open(id, { again: true });
  if (app.flow) remember(mine, null);
  toast("This workflow was changed elsewhere at the same time. Undo brings back your version.");
  redraw();
}

/** Takes over what the server says about the open workflow. `keep` if the page is ahead of it. */
function take(view, keep = false) {
  const { workflow, advice = NOTHING, obstacles = [], order = [], ...file } = view;
  Object.assign(app, { advice, obstacles, order });
  if (keep) {
    // The text stays the base of the next save, which holds everything newer
    Object.assign(app.file, file, typedOnly ? { text: app.file.text } : {});
    return;
  }
  app.file = Object.assign(app.file ?? {}, { problem: null }, file);
  app.flow = workflow ?? null;
}

function noteName() {
  const { id, name } = app.file;
  const known = app.files.find((file) => file.id === id);
  if (known) known.name = name;
  else app.files.push({ id, name, run: null });
}

/** The person typed YAML. Gives the mistake in it, or null. */
export async function typed(text) {
  const { file } = app;
  let view;
  try {
    view = await dashboard.ask({ draft: { text } });
  } catch (error) {
    return { line: 0, text: error.message };
  }
  if (app.file !== file) return null;
  if (view.problem) return view.problem;
  remember(app.flow ?? view.workflow, "text");
  file.text = text;
  file.problem = null;
  Object.assign(app, { flow: view.workflow, advice: view.advice, obstacles: view.obstacles, order: view.order });
  typedOnly = true;
  changed();
  return null;
}

/** Lets the server change the workflow: `how` is { tidy: true } or { fix: name }. */
export async function draft(how) {
  const { file, flow } = app;
  const view = await tryTo({ draft: { text: file.text, workflow: flow, ...how } });
  if (!view || app.file !== file) return [];
  change((flow) => Object.assign(flow, view.workflow));
  return view.changed;
}

/* ---- Opening ---- */

export async function loadList() {
  const list = await dashboard.ask({ list: {} });
  app.types = new Map(list.types.map((type) => [type.name, type]));
  const { user, controls, directions, days, files } = list;
  Object.assign(app, { user, controls, directions, days, files });
}

/** Shows a workflow. With `again` it is the same one, and undo stays. */
export async function open(id, { again = false } = {}) {
  if (!again) await save();
  const view = await tryTo({ open: { id } });
  if (!view) return false;
  if (!again) {
    [past, future, lastKey] = [[], [], null];
    app.selected.clear();
    app.line = null;
    app.run = null;
    app.file = null;
    app.unsaved = "";
  }
  dirty = false;
  take(view);
  const going = view.runs.find((run) => !isOver(run));
  if (going && app.run?.id !== going.id) await showRun(going.id);
  redraw();
  return true;
}

/** An empty workflow, which gets a file with the first change. */
export function openNew(name = "Untitled workflow") {
  [past, future, lastKey, dirty] = [[], [], null, false];
  const file = { id: null, version: "", text: "", runs: [], on: null, problem: null };
  const flow = { name, description: "", cards: [] };
  Object.assign(app, { file, flow, advice: NOTHING, obstacles: [], order: [], run: null, line: null, unsaved: "" });
  app.selected.clear();
  redraw();
}

export async function create(name) {
  await save();
  openNew(name);
  dirty = true;
  await save();
}

export async function removeFile() {
  const { id } = app.file;
  dirty = false;
  if (id && !(await tryTo({ do: "delete", id }))) return;
  app.files = app.files.filter((file) => file.id !== id);
  app.file = null;
  await openFirst();
  if (id) toast("Deleted. The file is kept in ~/.local/state/mainlib/deleted/workflows.");
}

/** Opens what is running, or the first one, or an empty canvas. */
export async function openFirst() {
  const first = app.files.find((file) => file.run) ?? app.files[0];
  if (!first || !(await open(first.id))) openNew();
}

export async function turn(on) {
  await save();
  const { id, version } = app.file;
  const view = await tryTo(on ? { do: "turn_on", id, version } : { do: "turn_off", id });
  if (view) take(view, dirty);
  redraw();
}

/* ---- Runs ---- */

export async function showRun(id) {
  const answer = await tryTo({ status: { run: id } });
  if (answer && answer.run.file === app.file?.id) app.run = answer.run;
  redraw();
}

export function closeRun() {
  app.run = null;
  redraw();
}

/** Starts, answers, stops or goes on with a run. */
export async function runDo(what, more = {}) {
  if (what === "run") await save();
  const { id, version } = app.file;
  const request = what === "run" ? { do: what, id, version } : { do: what, id, run: app.run.id, ...more };
  const answer = await tryTo(request);
  if (answer) app.run = answer.run;
  redraw();
}

/* ---- What happens elsewhere ---- */

async function lookAgain() {
  if (document.hidden || saving || !app.file) return;
  // Drawing for no reason would disturb whoever is selecting text
  const seen = () => JSON.stringify([app.files, app.file, app.obstacles, app.lost]);
  const old = seen();
  try {
    const { files } = await dashboard.ask({ list: {} });
    app.files = files;
    const { id } = app.file;
    if (id && !dirty) {
      if (!files.some((file) => file.id === id)) {
        app.file = null;
        toast("This workflow was deleted.");
        return await openFirst();
      }
      const view = await dashboard.ask({ open: { id } });
      if (app.file?.id === id && !dirty && !saving) takeNews(view);
    }
  } catch {
    // The dashboard says so when the connection is gone, and this looks again soon
  }
  if (seen() !== old) redraw();
}

function takeNews(view) {
  const old = app.flow;
  const news = view.version !== app.file.version;
  if (!news) {
    Object.assign(app.file, { runs: view.runs, on: view.on });
    app.obstacles = view.obstacles ?? [];
    return;
  }
  take(view);
  if (old) remember(old, null);
}

/**
 * `show(what)` runs when someone wants to see a workflow or a card. `inView()` says whether the
 * person is looking at this page.
 */
export function listen(show, inView) {
  dashboard.events(async ({ type, data }) => {
    if (type === "lost") {
      app.lost = true;
      return redraw();
    }
    if (type === "again") {
      if (app.lost) {
        app.lost = false;
        redraw();
      }
      if (app.run) await showRun(app.run.id);
      return lookAgain();
    }
    if (type === "notify") {
      // The bar over the canvas already says what the open workflow waits for
      const seen = data.level === "warning" && data.file === app.file?.id && inView();
      return seen ? undefined : dashboard.notify(data.text);
    }
    if (type === "show") return show(data);
    if (type === "file" && !(data.id === app.file?.id && data.version === app.file.version)) return lookAgain();
    if (type === "run") {
      const known = app.files.find((file) => file.id === data.file);
      if (known) known.run = isOver(data) ? null : data.state;
      if (data.file === app.file?.id && (!app.run || app.run.id === data.id || isOver(app.run))) await showRun(data.id);
      else redraw();
      if (isOver(data)) lookAgain();
    }
  });
  setInterval(lookAgain, LOOK_AGAIN);
  addEventListener("visibilitychange", lookAgain);
  // Leaving the page must not lose the last half second
  addEventListener("pagehide", save);
}
