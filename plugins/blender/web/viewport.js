// The big part of the page: the 3D view or the pictures of a render, the buttons over it, and
// the frames below it.

import { h, icon } from "/dom.js";
import { direction, minus, multiply, placeOf, point, times, unit } from "./math.js";
import { cameraLens, lensOf, matrixOf, movedBy, onPlane, pick, placesOf, toView, upright, withDraft } from "./model.js";
import { draw, edit, isChanging, loadPicture, project, scene, shownRender, state } from "./store.js";
import { onScreen, makeViewer } from "./viewer.js";
import { doing, framesOf, nearest } from "./words.js";
import { button, chooser } from "./parts.js";

const STEEPEST = Math.PI / 2 - 0.001;
/** How far a pointer may move and still be a click. */
const STILL = 4;

const canvas = h("canvas", { class: "bl-canvas", tabindex: "0", role: "img", "aria-label": "3D scene. Arrow keys turn it, plus and minus zoom. Click an object to select it." });
const image = h("img", { class: "bl-picture", alt: "" });
const frame = h("div", { class: "bl-frame" });
const words = h("p", { class: "bl-caption", role: "status" });
export const top = h("div", { class: "bl-tools" });
export const empty = h("div", { class: "bl-nothing" });
export const el = h("section", { class: "bl-view", "aria-label": "View" }, canvas, image, frame, top, words, empty);

let viewer = null;
let problem = null;
try {
  viewer = makeViewer(canvas, () => see());
} catch (error) {
  problem = error.message;
}

let shownScene = null;
let places = new Map();
let view = null;
let colors = null;

/** Colours of the theme for the graphics card, which only knows numbers. */
function readColors() {
  const paper = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  const css = getComputedStyle(document.documentElement);
  const read = (name) => {
    paper.fillStyle = "#808080";
    paper.fillStyle = css.getPropertyValue(name).trim();
    paper.fillRect(0, 0, 1, 1);
    return [...paper.getImageData(0, 0, 1, 1).data.slice(0, 3)].map((v) => v / 255);
  };
  const text = read("--text");
  colors = { ground: read("--press"), mark: read("--accent"), grid: [...text, 0.16], things: [...text, 0.65], lines: text.map((v) => v ** 2.2) };
}
addEventListener("themechange", () => {
  colors = null;
  see();
});
new ResizeObserver(() => see()).observe(canvas);

const cameraNow = () => scene()?.objects.find((one) => one.name === scene().camera);

/** How the view looks at the scene now: { eye, lens, flat, part }. */
function sight() {
  const shape = canvas.clientWidth / Math.max(1, canvas.clientHeight);
  const camera = state.through && cameraNow();
  if (!camera) return { eye: matrixOf(state.look), lens: lensOf(shape), flat: false };
  const { all, part } = cameraLens({ ...camera.camera, ...(state.drafts.get(camera.name)?.lens && { lens: state.drafts.get(camera.name).lens }) }, scene().render.size, shape);
  const world = places.get(camera.name)?.world ?? camera.world;
  // A camera that was scaled still sees the same
  const [x, y, z] = [0, 4, 8].map((i) => unit(world.slice(i, i + 3)));
  return { eye: [...x, 0, ...y, 0, ...z, 0, ...placeOf(world), 1], lens: all, flat: camera.camera.flat, part };
}

/** Draws the 3D view. Cheap enough for every step of a movement. */
export function see() {
  if (!viewer || state.mode !== "scene") return;
  const now = scene();
  if (state.open !== shownScene) {
    shownScene = state.open;
    viewer.show(now, state.open?.shapes);
  }
  if (!now || !state.look) return;
  if (!colors) readColors();
  places = placesOf(now, state.drafts, state.frame);
  const { eye, lens, flat, part } = sight();
  view = viewer.draw({ eye, lens, flat, far: state.look.far, places, drafts: state.drafts, chosen: state.chosen, wire: state.wire, through: state.through, colors }) ?? view;
  frame.hidden = !part;
  if (part) frame.style.inset = `${(50 * (1 - part[1])).toFixed(2)}% ${(50 * (1 - part[0])).toFixed(2)}%`;
}

/** From the eye through a point of the view. */
function ray(event) {
  const area = canvas.getBoundingClientRect();
  const [x, y] = [((event.clientX - area.left) / area.width) * 2 - 1, 1 - ((event.clientY - area.top) / area.height) * 2];
  const { eye, lens, flat } = sight();
  if (flat) return [point(eye, [x * lens[0], y * lens[1], 0]), direction(eye, [0, 0, -1])];
  return [placeOf(eye), unit(direction(eye, [x * lens[0], y * lens[1], -1]))];
}

function clicked(event) {
  const now = scene();
  if (!now) return;
  const area = canvas.getBoundingClientRect();
  // A light or a camera is only a sign, so near is enough
  let [best, name] = [14, null];
  for (const one of now.objects) {
    if (!["light", "camera", "empty"].includes(one.type) || withDraft(one, state.drafts).hidden || (state.through && one.name === now.camera)) continue;
    const at = view && onScreen(view, placeOf(places.get(one.name).world));
    const far = at && Math.hypot(at[0] * area.width + area.left - event.clientX, at[1] * area.height + area.top - event.clientY);
    if (far !== null && far < best) [best, name] = [far, one.name];
  }
  state.chosen = name ?? pick(now, state.open.shapes, places, state.drafts, ...ray(event));
  draw();
}

// ---------------------------------------------------------------- pointers and keys

const fingers = new Map();
let held = null;

/** Turning or shifting the view ends the view through the camera, from the same place. */
function leaveCamera() {
  if (!state.through) return;
  const camera = cameraNow();
  if (camera) {
    const world = places.get(camera.name)?.world ?? camera.world;
    const ahead = times(unit(world.slice(8, 11)), -1);
    const { far } = state.look;
    state.look = { far, target: placeOf(world).map((v, i) => v + ahead[i] * far), turn: Math.atan2(-ahead[0], ahead[1]), tilt: Math.asin(Math.max(-1, Math.min(1, -ahead[2]))) };
  }
  state.through = false;
  draw();
}

function turn(x, y) {
  leaveCamera();
  state.look.turn -= x * 0.008;
  state.look.tilt = Math.max(-STEEPEST, Math.min(STEEPEST, state.look.tilt + y * 0.008));
}

function shift(x, y) {
  leaveCamera();
  const eye = matrixOf(state.look);
  const [, high] = lensOf(canvas.clientWidth / Math.max(1, canvas.clientHeight));
  const step = (2 * high * state.look.far) / Math.max(1, canvas.clientHeight);
  const way = direction(eye, [-x * step, y * step, 0]);
  state.look.target = state.look.target.map((v, i) => v + way[i]);
}

function zoom(by) {
  leaveCamera();
  state.look.far = Math.max(1e-4, Math.min(1e7, state.look.far * by));
}

/** Where the chosen object would go: over the ground, or up and down with Shift. */
function dragTo(event) {
  const [from, along] = ray(event);
  const facing = held.up ? upright(along) : [0, 0, 1];
  const at = onPlane(from, along, held.start, facing);
  if (!at) return;
  held.first ??= at;
  const way = minus(at, held.first);
  const change = held.up ? [0, 0, way[2]] : [way[0], way[1], 0];
  const location = movedBy({ ...held.object, base: held.base }, change);
  state.drafts.set(held.object.name, { ...state.drafts.get(held.object.name), location });
}

canvas.addEventListener("pointerdown", (event) => {
  if (!scene() || !state.look) return;
  canvas.focus({ preventScroll: true });
  canvas.setPointerCapture(event.pointerId);
  fingers.set(event.pointerId, [event.clientX, event.clientY]);
  const one = scene().objects.find((o) => o.name === state.chosen);
  const how = event.button === 1 || event.button === 2 || event.shiftKey ? (state.tool === "move" && event.button === 0 ? "move" : "pan") : state.tool;
  held = { x: event.clientX, y: event.clientY, far: 0, how };
  if (how === "move" && one && !one.linked) {
    const place = places.get(one.name);
    const parent = one.parent ? places.get(one.parent)?.moved : null;
    const base = parent ? multiply(parent, one.base) : one.base;
    held = { ...held, object: { ...one, location: withDraft(one, state.drafts).location }, base, start: placeOf(place.world), up: event.shiftKey };
  } else if (how === "move") held.how = "orbit";
});

canvas.addEventListener("pointermove", (event) => {
  const before = fingers.get(event.pointerId);
  if (!before || !held) return;
  const [x, y] = [event.clientX - before[0], event.clientY - before[1]];
  held.far += Math.abs(x) + Math.abs(y);
  if (fingers.size === 2) {
    const [other] = [...fingers].filter(([id]) => id !== event.pointerId).map(([, at]) => at);
    const wide = (at) => Math.hypot(at[0] - other[0], at[1] - other[1]) || 1;
    zoom(wide(before) / wide([event.clientX, event.clientY]));
    shift(x / 2, y / 2);
    held.far = Infinity;
  } else if (held.far > STILL) {
    if (held.how === "move") dragTo(event);
    else if (held.how === "pan") shift(x, y);
    else turn(x, y);
  } else return;
  fingers.set(event.pointerId, [event.clientX, event.clientY]);
  requestAnimationFrame(see);
});

function letGo(event) {
  if (!fingers.delete(event.pointerId) || fingers.size) return;
  const was = held;
  held = null;
  if (!was) return;
  if (event.type === "pointercancel") {
    if (was.object) state.drafts.delete(was.object.name);
  } else if (was.far <= STILL) return clicked(event);
  else if (was.object && was.first) edit({ change: "set", object: was.object.name, location: state.drafts.get(was.object.name).location });
  draw();
}
canvas.addEventListener("pointerup", letGo);
canvas.addEventListener("pointercancel", letGo);
canvas.addEventListener("contextmenu", (event) => event.preventDefault());
canvas.addEventListener(
  "wheel",
  (event) => {
    if (!scene() || !state.look) return;
    event.preventDefault();
    zoom(1.0015 ** (event.deltaMode ? event.deltaY * 30 : event.deltaY));
    requestAnimationFrame(see);
  },
  { passive: false },
);
canvas.addEventListener("keydown", (event) => {
  if (!scene() || event.ctrlKey || event.metaKey || event.altKey) return;
  const move = { ArrowLeft: [-20, 0], ArrowRight: [20, 0], ArrowUp: [0, -20], ArrowDown: [0, 20] }[event.key];
  if (move) event.shiftKey || state.tool === "pan" ? shift(...move) : turn(...move);
  else if (event.key === "+" || event.key === "=") zoom(0.85);
  else if (event.key === "-") zoom(1.18);
  else if (event.key === "Escape") {
    state.chosen = null;
    return draw();
  } else return;
  event.preventDefault();
  see();
});

// ---------------------------------------------------------------- what is around the view

export function tools() {
  const now = project();
  const busy = isChanging();
  return [
    state.projects.length > 0 && h("select", { class: "bl-pick", "data-key": "project", "data-change": "project", "aria-label": "Project" }, state.projects.map(({ name }) => h("option", { value: name, selected: name === state.project }, name))),
    button("New", "new-project", { "data-key": "new", title: "Make a new project" }),
    now && [
      chooser("mode", "What to show", [["scene", "Scene"], ["render", "Render"]], state.mode),
      state.mode === "scene" && chooser("tool", "What dragging does", [["orbit", "Orbit"], ["pan", "Pan"], ["move", "Move"]], state.tool),
      h("span", { class: "bl-strip", "data-key": "undo", role: "group", "aria-label": "Undo and redo" },
        h("button", { class: "button square", "data-do": "undo", disabled: !now.undo || busy, "aria-label": "Undo", title: now.undo ? `Undo: ${now.undo}` : "Nothing to undo" }, icon("undo")),
        h("button", { class: "button square", "data-do": "redo", disabled: !now.redo || busy, "aria-label": "Redo", title: now.redo ? `Redo: ${now.redo}` : "Nothing to redo" }, icon("redo"))),
      h("span", { class: "bl-gap", "data-key": "gap" }),
      state.mode === "scene" && scene() && [
        button("Wire", "wire", { "data-key": "wire", "aria-pressed": String(state.wire) }),
        scene().camera && button("Camera", "through", { "data-key": "camera", "aria-pressed": String(state.through), title: "Look through the camera" }),
        scene().camera && !state.through && button("Camera to view", "camera-here", { "data-key": "to-view", title: "Move the camera to where you are looking from" }),
      ],
    ],
  ];
}

export function nothing() {
  if (!state.loaded) return "Loading";
  if (!state.projects.length) return [h("b", {}, "No projects yet"), h("p", {}, "Make one here, or put .blend files in this folder on the server:"), h("code", {}, "~/blender"), h("button", { class: "button main", "data-do": "new-project" }, "New project")];
  if (state.mode === "render") {
    const job = shownRender();
    if (state.picture?.url && job) return null;
    if (state.picture?.error) return h("p", {}, state.picture.error);
    return job ? h("p", {}, "The first picture is not ready yet.") : [h("p", {}, "This project has no renders yet."), h("button", { class: "button", "data-do": "side", "data-side": "render" }, "Set up a render")];
  }
  if (state.trouble && !scene()) return [h("p", {}, state.trouble.text), h("button", { class: "button", "data-do": "open" }, "Try again")];
  if (!scene()) return state.ability.problem ? h("p", {}, "The scene is shown once Blender works on this server.") : h("p", {}, state.ability.known ? "Blender opens the project" : "Checking what works on this server");
  if (problem) return h("p", {}, `${problem} Everything else on this page works.`);
  return null;
}

function caption() {
  if (state.mode === "render") {
    const job = shownRender();
    if (!job || !state.picture?.url) return "";
    return [`Job ${job.id}, frame ${state.picture.frame}`, doing(job)].filter(Boolean).join(". ");
  }
  const now = scene();
  if (!now) return "";
  if (state.unsent.length || isChanging()) return "Saving the change";
  if (state.trouble) return state.trouble.text;
  if (now.missing.length) return `${now.missing.length === 1 ? "A file is" : `${now.missing.length} files are`} missing: ${now.missing.slice(0, 3).join(", ")}`;
  if (state.tool === "move") return state.chosen ? `Drag to move ${state.chosen}, with Shift up and down` : "Select an object, then drag it";
  if (now.simplified || now.left_out) return "Large scene: shapes are simplified here, not in renders";
  return "";
}

export function show() {
  const pictures = state.mode === "render";
  canvas.hidden = pictures || !scene() || !viewer;
  image.hidden = !pictures || !state.picture?.url;
  if (!image.hidden && image.getAttribute("src") !== state.picture.url) image.src = state.picture.url;
  if (!image.hidden) image.alt = `Render of ${state.project}, frame ${state.picture.frame}`;
  if (pictures) frame.hidden = true;
  const text = caption();
  words.hidden = !text;
  if (words.textContent !== text) words.textContent = text;
  see();
}

/** Puts the camera where the view is. */
export function cameraHere() {
  const camera = cameraNow();
  const place = camera && toView(camera, state.look, camera.parent ? places.get(camera.parent)?.moved : null);
  if (place) edit({ change: "set", object: camera.name, ...place });
}

// ---------------------------------------------------------------- frames

/** The first and last frame of the bar below the view. */
export function span() {
  if (state.mode === "render") {
    const frames = shownRender() ? framesOf(shownRender()) : [];
    if (frames.length) return [frames[0], frames.at(-1)];
  }
  const frames = scene()?.frames;
  return frames ? [frames.start, Math.max(frames.start, frames.end)] : [1, 1];
}

export function timeline() {
  const [first, last] = span();
  const at = Math.max(first, Math.min(last, state.frame));
  const keys = state.mode === "scene" ? (scene()?.objects.find((one) => one.name === state.chosen)?.keys ?? []) : [];
  const still = first === last || (state.mode === "scene" && !scene()?.movement);
  return [
    h("button", { class: "button", "data-do": "play", disabled: still, title: still ? "Nothing moves here" : null }, state.playing ? "Pause" : "Play"),
    h("div", { class: "bl-track" }, h("input", { type: "range", min: first, max: last, value: at, "data-input": "frame", "aria-label": "Frame", disabled: first === last }), keysOf(keys, first, last)),
    h("label", { class: "bl-at" }, h("input", { class: "input", type: "number", min: "0", value: at, "data-change": "frame", "aria-label": "Go to frame" }), h("span", { class: "muted" }, ` of ${last}`)),
  ];
}

/** Marks for the keyframes of the chosen object. Drawn, because a style on an element is not allowed. */
function keysOf(keys, first, last) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("class", "bl-keys");
  svg.setAttribute("aria-hidden", "true");
  for (const key of keys.filter((at) => at >= first && at <= last && last > first)) {
    const mark = document.createElementNS("http://www.w3.org/2000/svg", "rect");
    for (const [name, value] of Object.entries({ x: `${(((key - first) / (last - first)) * 100).toFixed(2)}%`, width: 2, height: 6 })) mark.setAttribute(name, value);
    svg.append(mark);
  }
  return svg;
}

let since = 0;
let from = 0;
/** One step of playing, at the speed of the scene. */
function step(at) {
  if (!state.playing) return;
  const [first, last] = span();
  const rate = scene()?.frames.rate || 24;
  if (!since) [since, from] = [at, state.frame >= last ? first : state.frame];
  const next = first + ((Math.floor(((at - since) / 1000) * rate) + from - first) % (last - first + 1));
  if (next !== state.frame) goTo(next);
  requestAnimationFrame(step);
}

export function play() {
  state.playing = !state.playing;
  since = 0;
  if (state.playing) requestAnimationFrame(step);
  draw();
}

export function goTo(at) {
  state.frame = at;
  if (state.mode === "render") {
    const job = shownRender();
    if (job && nearest(framesOf(job), at) !== state.picture?.frame) loadPicture();
  }
  draw();
}
