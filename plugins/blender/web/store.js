// What the page knows, and the way it asks the program. Everything on screen is drawn from
// `state`; change it, then call `draw()`.

import { toast } from "/dom.js";
import { dashboard } from "/kit.js";
import { bytesOf, firstLook, joined } from "./model.js";
import { framesOf, inOrder, isBusy, isOver, nearest } from "./words.js";

export const state = {
  /** The answer to `get: all`, see `get` in src/api.rs. */
  projects: [],
  jobs: [],
  settings: null,
  ability: { known: false, devices: [], problem: null },
  paused: false,
  folder: "",

  loaded: false,
  lost: false,
  project: "",
  /** The scene of the project: { of, stamp, scene, shapes }. */
  open: null,
  /** Why there is no scene: { text } or null. */
  trouble: null,
  /** The name of the chosen object. */
  chosen: null,
  /** What was changed and is not in the scene yet: a Map from a name to its new values. */
  drafts: new Map(),
  /** Changes that wait until the one before is saved. */
  unsent: [],
  frame: 1,
  playing: false,
  /** scene: the 3D view. render: the pictures of a render. */
  mode: "scene",
  tool: "orbit",
  wire: false,
  /** True while the view is through the camera. */
  through: false,
  /** Who looks at the scene from where, see `firstLook`. */
  look: null,
  side: "objects",
  bottom: "script",
  find: "",
  /** The render on screen, and the picture: { job, frame, url }. */
  render: null,
  picture: null,
  /** The log on screen: { id, text, next }. */
  log: null,
  /** What was filled in for the next render. Empty means: as in the project. */
  form: { which: "now", frames: "" },
  /** A mistake in a form: { field, text }. */
  wrong: null,
  /** The script that ran last: { id, line, error } if it had a mistake. */
  mistake: null,
  /** Settings as text instead of fields. */
  asText: false,
  /** Commands and their answers. */
  said: [],
};

let drawing = false;
let paint = () => {};
export const onDraw = (f) => (paint = f);

/** Draws soon, once for everything that changed in the meantime. */
export function draw() {
  if (drawing) return;
  drawing = true;
  // Not requestAnimationFrame: a tab in the background gets none
  setTimeout(() => {
    drawing = false;
    paint();
  });
}

export const inWords = (error) => [error.message, error.hint].filter(Boolean).join(" ");

/** Asks the program. A refusal is shown to the person and gives null. */
export async function tell(request) {
  try {
    return await dashboard.ask(request);
  } catch (error) {
    toast(inWords(error));
    return null;
  }
}

export const project = () => state.projects.find((one) => one.name === state.project);
export const scene = () => (state.open?.of === state.project ? state.open.scene : null);
export const object = () => scene()?.objects.find((one) => one.name === state.chosen) ?? null;
export const jobOf = (id) => state.jobs.find((job) => job.id === id);
export const running = () => state.jobs.find((job) => job.status === "running" && job.kind === "render") ?? state.jobs.find((job) => job.status === "running");
export const renders = () => state.jobs.filter((job) => job.kind === "render" && job.project === state.project);
/** The render whose pictures are shown: the one someone chose, or the newest with a picture. */
export const shownRender = () => {
  const mine = renders();
  return mine.find((job) => job.id === state.render) ?? mine.filter((job) => job.pictures).at(-1) ?? null;
};
/** Whether the project is being changed. */
export const isChanging = () => state.jobs.some((job) => job.project === state.project && job.kind !== "render" && isBusy(job));

export async function loadAll() {
  const answer = await tell({ get: "all" });
  if (!answer) return false;
  const { projects, jobs, settings, ability, paused, folder } = answer;
  Object.assign(state, { projects, jobs, settings, ability, paused, folder, loaded: true, lost: false });
  if (!project()) await choose(inOrder(jobs).find((job) => projects.some((one) => one.name === job.project))?.project ?? projects[0]?.name ?? "");
  else await loadScene();
  if (state.log) loadLog(state.log.id);
  draw();
  return true;
}

export async function choose(name) {
  if (name !== state.project) {
    Object.assign(state, { project: name, open: null, trouble: null, chosen: null, unsent: [], look: null, playing: false, through: false, render: null, picture: null, mode: "scene", form: { which: "now", frames: "" }, wrong: null });
    state.drafts.clear();
  }
  draw();
  await loadScene();
  loadPicture();
}

/** Puts the parts of a long file together. */
async function whole(request) {
  const parts = [];
  let [from, size] = [0, 1];
  let answer = null;
  while (from < size) {
    answer = await dashboard.ask({ ...request, from });
    parts.push(bytesOf(answer.data));
    if (answer.next === from) break;
    [from, size] = [answer.next, answer.size];
  }
  const all = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
  let at = 0;
  for (const part of parts) {
    all.set(part, at);
    at += part.length;
  }
  return all;
}

let loading = 0;
/** Gets the scene of the project, if it is another one than the page has. */
export async function loadScene() {
  const name = state.project;
  const mine = ++loading;
  if (!name) return;
  try {
    const answer = await dashboard.ask({ get: "scene", id: name });
    if (mine !== loading) return;
    if (answer.waiting) return;
    if (answer.failed) {
      state.trouble = { text: answer.failed };
      return draw();
    }
    if (state.open?.of === name && state.open.stamp === answer.stamp) return settle();
    const shapes = answer.size ? await whole({ get: "shapes", id: name, stamp: answer.stamp }) : new Uint8Array();
    if (mine !== loading) return;
    const first = state.open?.of !== name;
    state.open = { of: name, stamp: answer.stamp, scene: answer.scene, shapes };
    state.trouble = null;
    if (first) state.frame = answer.scene.frames.now;
    state.look ??= firstLook(answer.scene);
    if (!object()) state.chosen = null;
    settle();
  } catch (error) {
    if (mine !== loading) return;
    // Between the two answers the project may have changed. The event about that comes next
    if (!/changed since/.test(error.message)) state.trouble = { text: inWords(error) };
  }
  draw();
}

/** The scene on screen is what Blender has, so the page's own idea of it can go. */
function settle() {
  if (!state.unsent.length && !isChanging()) state.drafts.clear();
}

// ---------------------------------------------------------------- changes

/** Changes the project. The page shows it at once, Blender saves it a moment later. */
export function edit(change) {
  if (change.change === "set") {
    const { change: _, object: name, ...values } = change;
    state.drafts.set(name, { ...state.drafts.get(name), ...values });
  }
  state.unsent = joined(state.unsent, change);
  flush();
  draw();
}

let sending = false;
/** Sends what waits, once the change before is saved: quick changes become one step to undo. */
async function flush() {
  if (sending || !state.unsent.length || isChanging()) return;
  sending = true;
  const changes = state.unsent;
  state.unsent = [];
  const answer = await tell({ do: "edit", id: state.project, changes });
  if (answer) added(answer.job);
  else state.drafts.clear();
  sending = false;
  draw();
  flush();
}

// ---------------------------------------------------------------- pictures and logs

const pictures = new Map();
const KEPT = 60;

/** Shows the picture of the render at the frame. */
export async function loadPicture() {
  const job = shownRender();
  const frame = job && nearest(framesOf(job), state.frame);
  if (!job || frame === null) {
    if (state.picture) Object.assign(state, { picture: null });
    return draw();
  }
  const key = `${job.id}/${frame}`;
  if (state.picture?.key === key) return;
  let url = pictures.get(key);
  if (!url) {
    try {
      const bytes = await whole({ get: "picture", id: String(job.id), frame });
      url = URL.createObjectURL(new Blob([bytes], { type: "image/jpeg" }));
    } catch (error) {
      state.picture = { key, job: job.id, frame, url: null, error: inWords(error) };
      return draw();
    }
    pictures.set(key, url);
    // The oldest go, so that a long animation does not fill the memory
    for (const old of pictures.keys()) {
      if (pictures.size <= KEPT) break;
      URL.revokeObjectURL(pictures.get(old));
      pictures.delete(old);
    }
  }
  const now = shownRender();
  if (now?.id === job.id && nearest(framesOf(now), state.frame) === frame) state.picture = { key, job: job.id, frame, url };
  draw();
}

let reading = false;
let more = false;
/** Shows the log of a job, or what is new in it. */
export async function loadLog(id) {
  if (state.log?.id !== id) state.log = { id, text: "", next: 0 };
  more = reading;
  if (reading) return;
  reading = true;
  const { log } = state;
  try {
    const answer = await dashboard.ask({ get: "log", id: String(id), from: log.next });
    const text = answer.from === log.next ? log.text + answer.text : answer.text;
    // Only the end of a long log, so that the page stays quick
    if (state.log === log) Object.assign(log, { next: answer.next, text: text.slice(-300_000) });
  } catch (error) {
    if (state.log === log) log.text ||= inWords(error);
  }
  reading = false;
  draw();
  if (more || state.log !== log) loadLog(state.log.id);
}

// ---------------------------------------------------------------- news of the program

export function take({ type, data }) {
  if (type === "again") loadAll();
  else if (type === "lost") state.lost = true;
  else if (type === "job") takeJob(data);
  else if (type === "removed") state.jobs = state.jobs.filter((job) => job.id !== data.id);
  else if (type === "scene" && data.project === state.project) loadScene();
  else if (type === "projects") {
    state.projects = data;
    if (!project()) choose(data[0]?.name ?? "");
    else loadScene();
  } else if (type === "settings") state.settings = data;
  else if (type === "ability") {
    state.ability = data;
    if (!scene()) loadScene();
  } else if (type === "paused") state.paused = data.paused;
  else if (type === "log" && data.id === state.log?.id && state.bottom === "log") loadLog(data.id);
  draw();
}

/** Takes in a job from an answer. News about it can be here already, and that is newer. */
export function added(job) {
  if (!jobOf(job.id)) takeJob(job);
}

/** Takes in what is new about a job. */
function takeJob(job) {
  const at = state.jobs.findIndex((one) => one.id === job.id);
  const before = state.jobs[at];
  if (at < 0) state.jobs.push(job);
  else state.jobs[at] = job;
  if (job.project === state.project) {
    if (job.kind === "render" && job.pictures !== before?.pictures) loadPicture();
    if (job.kind !== "render" && isOver(job)) {
      if (job.status !== "done") {
        state.drafts.clear();
        if (before && job.kind === "edit" && job.status === "failed") toast(job.error ?? "The change was not made.");
      }
      flush();
    }
    if (job.kind === "script" && isOver(job) && state.mistake?.id === job.id) Object.assign(state.mistake, { error: job.error ?? null, line: job.line ?? null, over: true });
  }
  if (before && before.status !== job.status && document.visibilityState === "hidden") {
    const words = { asking: "needs your answer", failed: "failed" }[job.status] ?? (job.kind === "render" && job.status === "done" ? "is done" : null);
    if (words) dashboard.notify(`${job.project}: ${job.words} ${words}.`);
  }
}
