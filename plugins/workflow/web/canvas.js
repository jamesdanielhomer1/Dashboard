// The canvas: cards, the lines between them, and moving around. What a card can hold comes from
// the server; how a line runs comes from model.js.

import { h, toast } from "/dom.js";
import { icon, svg, typeIcon } from "./icons.js";
import { openMenu } from "./menu.js";
import { addCard, addCopies, after, before, bounds, connect, disconnect, find, freeSpot, inside, isArea, lines, pathOf, removeCards, route, snap, viewOf } from "./model.js";
import { app, change, select, selectLine, titleOf } from "./state.js";

const [SMALLEST, LARGEST] = [0.15, 2];
/** How far the pointer moves before a press becomes a drag. */
const DRAG_FROM = 4;
const STATES = {
  running: "Running", needs_you: "Needs you", done: "Done", failed: "Failed", declined: "Declined",
  unknown: "Not known", stopped: "Stopped", not_run: "Not run", waiting: "Waiting",
};
export const stateName = (state) => STATES[state] ?? state;

const groups = h("div");
const wires = svg("svg", { class: "wires", "aria-hidden": "true" });
const nodes = h("div");
const world = h("div", { class: "world" }, groups, wires, nodes);
const marquee = h("div", { class: "marquee", hidden: true });
export const canvas = h("section", { class: "canvas", "aria-label": "Canvas" }, world, marquee);

/** Where we look from: the place of the point 0, 0 and the size of everything. */
let view = { x: 0, y: 0, z: 1 };
const boxes = new Map();
const kindOf = (card) => app.types.get(card.type)?.kind ?? "area";
const typeOf = (card) => app.types.get(card.type);

/* ---- Drawing ---- */

function pills(title, cards, mark) {
  if (!cards.length) return null;
  return [h("small", {}, title), h("div", { class: "pills" }, cards.map((card) => h("span", { class: "pill data" }, typeIcon(typeOf(card)), h("span", {}, titleOf(card)), mark)))];
}

function badge(card) {
  const step = app.run?.steps[card.id];
  if (step && step.state !== "waiting") return h("span", { class: `badge ${step.state}` }, stateName(step.state));
  if (card.edited_by) return h("span", { class: "badge edited" }, `Edited by ${card.edited_by}`);
  return null;
}

function drawArea(card) {
  const inner = card.type === "note" ? [card.name] : [h("span", {}, card.name)];
  const el = h("div", { class: `node area ${card.type}`, "aria-label": `${typeOf(card).label}: ${card.name}` }, inner, h("i", { class: "resize" }));
  const [w, hh] = card.size ?? (card.type === "note" ? [200, 120] : [360, 260]);
  el.style.width = `${w}px`;
  el.style.height = `${hh}px`;
  return el;
}

/** "Every night: fill in the time" is on the card itself, so its name is left out. */
function withoutName(problem) {
  const words = problem.slice(problem.indexOf(": ") + 2);
  return words[0].toUpperCase() + words.slice(1);
}

function drawCard(card) {
  const type = typeOf(card);
  const isData = (other) => kindOf(other) === "data";
  const step = ["ai", "human", "system"].includes(type.kind);
  const ins = step ? pills("Inputs", before(app.flow, card.id).filter(isData)) : null;
  const outs = step ? pills("Outputs", after(app.flow, card.id).filter(isData)) : null;
  const controls = card.controls?.length ? h("div", { class: "part pills" }, card.controls.map((name) => h("span", { class: "pill" }, name))) : null;
  const obstacle = app.obstacles.find((one) => one.card === card.id);
  return h(
    "div",
    { class: `node ${type.kind}`, "aria-label": `${type.label}: ${titleOf(card)}` },
    h("div", { class: "head" }, h("span", { class: "mark" }, typeIcon(type)), h("div", {}, h("small", {}, type.label), h("strong", {}, titleOf(card)), card.description ? h("p", {}, card.description) : null)),
    ins || outs ? h("div", { class: "part" }, ins, outs) : null,
    controls,
    step ? h("div", { class: "foot-line" }, h("span", {}, card.direction || "Internal"), h("span", {}, card.runs_on || card.model || "")) : null,
    obstacle && !app.run ? h("p", { class: "obstacle" }, withoutName(obstacle.problem)) : null,
    badge(card),
    card.who ? h("span", { class: "who" }, card.who) : null,
    h("i", { class: "port in" }, icon("right")),
    h("i", { class: "port out" }, icon("right")),
  );
}

export function drawCanvas() {
  const focused = document.activeElement?.dataset?.id;
  groups.replaceChildren();
  nodes.replaceChildren();
  boxes.clear();
  const cards = app.flow?.cards ?? [];
  for (const card of cards) {
    const el = isArea(card) ? drawArea(card) : drawCard(card);
    const chosen = app.selected.has(card.id);
    el.dataset.id = card.id;
    el.tabIndex = 0;
    el.setAttribute("role", "button");
    el.setAttribute("aria-pressed", chosen);
    const state = app.run?.steps[card.id]?.state;
    if (state) el.classList.add(`is-${state}`);
    (card.type === "group" ? groups : nodes).append(el);
    moveTo(el, card.at ?? [0, 0]);
  }
  for (const el of [...groups.children, ...nodes.children]) {
    const [x, y] = find(app.flow, el.dataset.id).at ?? [0, 0];
    boxes.set(el.dataset.id, { x, y, w: el.offsetWidth, h: el.offsetHeight });
  }
  drawWires();
  if (focused) element(focused)?.focus({ preventScroll: true });
}

const element = (id) => world.querySelector(`[data-id="${CSS.escape(id)}"]`);
const moveTo = (el, [x, y]) => Object.assign(el.style, { left: `${x}px`, top: `${y}px` });

function drawWires(extra) {
  const others = [...boxes].filter(([id]) => !isArea(find(app.flow, id))).map(([, box]) => box);
  const drawn = lines(app.flow ?? { cards: [] }).map(({ from, to }) => {
    const [a, b] = [find(app.flow, from), find(app.flow, to)];
    if (!b) return null;
    const way = route(boxes.get(from), boxes.get(to), others);
    const path = pathOf(way);
    const [x, y] = way.at(-1);
    const kind = ["data", "touchpoint"].find((kind) => [kindOf(a), kindOf(b)].includes(kind)) ?? "";
    const chosen = app.line?.from === from && app.line.to === to;
    const states = [from, to].map((id) => app.run?.steps[id]?.state);
    const flowing = states[0] === "done" ? (states[1] === "running" ? "live" : states[1] === "done" ? "past" : "") : "";
    const el = svg("g", { class: `wire ${kind} ${chosen ? "chosen" : ""} ${flowing}` }, svg("path", { class: "hit", d: path }), svg("path", { class: "line", d: path }), svg("path", { class: "tip", d: `M${x + 3},${y}l-9,-5v10z` }));
    el.dataset.from = from;
    el.dataset.to = to;
    return el;
  });
  wires.replaceChildren(...drawn.filter(Boolean), ...(extra ? [extra] : []));
}

/* ---- Looking around ---- */

let onView = () => {};
export const onZoom = (tell) => (onView = tell);

function look(next = view) {
  view = next;
  world.style.transform = `translate(${view.x}px, ${view.y}px) scale(${view.z})`;
  const dots = 24 * view.z * (view.z < 0.5 ? 2 : 1);
  canvas.style.backgroundSize = `${dots}px ${dots}px`;
  canvas.style.backgroundPosition = `${view.x - dots / 2}px ${view.y - dots / 2}px`;
  onView(view.z);
}

const at = (x, y) => {
  const area = canvas.getBoundingClientRect();
  return [(x - area.left - view.x) / view.z, (y - area.top - view.y) / view.z];
};

export function zoom(by, x, y) {
  const area = canvas.getBoundingClientRect();
  const [cx, cy] = [x ?? area.left + area.width / 2, y ?? area.top + area.height / 2];
  const [wx, wy] = at(cx, cy);
  const z = Math.min(LARGEST, Math.max(SMALLEST, by === 1 ? 1 : view.z * by));
  look({ z, x: cx - area.left - wx * z, y: cy - area.top - wy * z });
}

export function showAll(first = false) {
  look(viewOf(bounds([...boxes.values()]), canvas.clientWidth, canvas.clientHeight, first));
}

/** Keeps the middle in the middle when the canvas gets another size. */
let width = 0;
new ResizeObserver(() => {
  if (width && canvas.clientWidth) look({ ...view, x: view.x + (canvas.clientWidth - width) / 2 });
  width = canvas.clientWidth;
}).observe(canvas);

/** Moves a card into view, if it is not. */
export function showCard(id) {
  const box = boxes.get(id);
  if (!box) return;
  const z = Math.max(view.z, 0.6);
  const [x, y] = [box.x * view.z + view.x, box.y * view.z + view.y];
  const seen = x > 10 && y > 20 && x + box.w * view.z < canvas.clientWidth - 10 && y + box.h * view.z < canvas.clientHeight - 60;
  if (seen && z === view.z) return;
  look({ z, x: canvas.clientWidth / 2 - (box.x + box.w / 2) * z, y: canvas.clientHeight / 2 - (box.y + box.h / 2) * z });
}

/* ---- Changing ---- */

/** Adds a card. `spot` is a point on the canvas, `line` the card that it is connected to. */
export function add(type, spot, line) {
  const size = { ai: [250, 150], human: [250, 150], system: [250, 150], area: type.name === "note" ? [200, 120] : [360, 260] }[type.kind] ?? [190, 80];
  const area = canvas.getBoundingClientRect();
  const [cx, cy] = at(area.left + area.width / 2, area.top + area.height / 2);
  const want = { x: cx - size[0] / 2, y: cy - size[1] / 2, w: size[0], h: size[1] };
  let id;
  change((flow) => {
    const card = addCard(flow, type, spot ?? freeSpot(want, [...boxes.values()]), app.user);
    if (line) line.out ? connect(flow, line.id, card.id) : connect(flow, card.id, line.id);
    ({ id } = card);
  });
  select([id]);
  if (!spot) showCard(id);
}

export function addMenu(x, y, line) {
  const spot = at(x, y);
  const types = [...app.types.values()].filter((type) => !line || type.kind !== "area");
  const place = (type) => {
    const wide = ["data", "touchpoint"].includes(type.kind) ? 190 : 250;
    return line && !line.out ? [spot[0] - wide, spot[1] - 40] : [spot[0], spot[1] - (line ? 40 : 0)];
  };
  openMenu(x, y, "Add a card", types.map((type) => ({ label: type.label, about: type.about, icon: typeIcon(type), kind: type.kind, act: () => add(type, place(type), line) })));
}

export function remove() {
  if (app.line) return change((flow) => disconnect(flow, app.line.from, app.line.to));
  const gone = new Set(app.selected);
  if (!gone.size) return;
  change((flow) => removeCards(flow, gone));
  toast(gone.size === 1 ? "Card deleted. Undo brings it back." : `${gone.size} cards deleted. Undo brings them back.`);
}

let copied = [];
export const copy = () => (copied = structuredClone(app.flow.cards.filter((card) => app.selected.has(card.id))));
export function paste(cards = copied) {
  if (!cards.length) return;
  let made;
  change((flow) => (made = addCopies(flow, cards)));
  // The next one lands beside this one, not on it
  if (cards === copied) copied = structuredClone(app.flow.cards.filter((card) => made.has(card.id)));
  select(made);
}
export const duplicate = () => paste(app.flow.cards.filter((card) => app.selected.has(card.id)));

export function group() {
  const around = bounds([...app.selected].map((id) => boxes.get(id)).filter(Boolean));
  if (!around) return;
  let id;
  change((flow) => {
    const card = addCard(flow, app.types.get("group"), [around.x - 40, around.y - 42], app.user);
    card.size = [around.w + 80, around.h + 76].map(snap);
    ({ id } = card);
  });
  select([id]);
}

/** Moves the chosen cards, for the arrow keys. */
export function nudge(x, y) {
  change((flow) => {
    for (const id of moving()) {
      const card = find(flow, id);
      card.at = [card.at[0] + x, card.at[1] + y];
    }
  }, "nudge");
}

/** The chosen cards, and everything in the chosen groups. */
function moving() {
  const all = new Set(app.selected);
  for (const id of app.selected) if (find(app.flow, id)?.type === "group") for (const other of inside(id, boxes)) all.add(other);
  return all;
}

/* ---- The pointer ---- */

/** Follows a press until it ends. `move` gets the distance; `end` whether it was a drag. */
function follow(event, { move, end }) {
  const start = [event.clientX, event.clientY];
  let dragged = false;
  const moved = (now) => {
    if (now.pointerId !== event.pointerId) return;
    const [x, y] = [now.clientX - start[0], now.clientY - start[1]];
    dragged ||= Math.hypot(x, y) > DRAG_FROM;
    if (dragged) move(x, y, now);
  };
  const ended = (last) => {
    if (last.pointerId !== event.pointerId) return;
    removeEventListener("pointermove", moved);
    removeEventListener("pointerup", ended);
    removeEventListener("pointercancel", ended);
    end(dragged && last.type === "pointerup", last);
  };
  addEventListener("pointermove", moved);
  addEventListener("pointerup", ended);
  addEventListener("pointercancel", ended);
}

function dragCards(event, id) {
  const adding = event.shiftKey || event.ctrlKey || event.metaKey;
  if (!app.selected.has(id)) select([id], adding);
  else if (adding) return select([id], true);
  const ids = moving();
  const from = new Map([...ids].map((id) => [id, { ...boxes.get(id) }]));
  let by = [0, 0];
  follow(event, {
    move(x, y) {
      by = [snap(x / view.z), snap(y / view.z)];
      for (const [id, box] of from) {
        Object.assign(boxes.get(id), { x: box.x + by[0], y: box.y + by[1] });
        moveTo(element(id), [box.x + by[0], box.y + by[1]]);
      }
      drawWires();
    },
    end(dragged) {
      if (!dragged) return adding || app.selected.size < 2 ? undefined : select([id]);
      change((flow) => {
        for (const [id, box] of from) if (find(flow, id)) find(flow, id).at = [box.x + by[0], box.y + by[1]];
      });
    },
  });
}

function resize(event, id) {
  const box = { ...boxes.get(id) };
  let size = [box.w, box.h];
  select([id]);
  follow(event, {
    move(x, y) {
      size = [Math.max(80, snap(box.w + x / view.z)), Math.max(40, snap(box.h + y / view.z))];
      const el = element(id);
      el.style.width = `${size[0]}px`;
      el.style.height = `${size[1]}px`;
    },
    end: (dragged) => dragged && change((flow) => (find(flow, id).size = size)),
  });
}

function drawLine(event, id, out) {
  const box = boxes.get(id);
  const start = out ? [box.x + box.w + 9, box.y + box.h / 2] : [box.x - 9, box.y + box.h / 2];
  let target = null;
  const mark = (el) => {
    target?.classList.remove("target");
    target = el && el.dataset.id !== id && !el.classList.contains("area") ? el : null;
    target?.classList.add("target");
  };
  follow(event, {
    move(x, y, now) {
      const end = at(now.clientX, now.clientY);
      drawWires(svg("path", { class: "line new", d: `M${start}L${end}` }));
      mark(document.elementFromPoint(now.clientX, now.clientY)?.closest?.(".node"));
    },
    end(dragged, last) {
      const other = target?.dataset.id;
      mark(null);
      drawWires();
      if (!dragged) return addMenu(last.clientX, last.clientY, { id, out });
      if (!other) return canvas.contains(document.elementFromPoint(last.clientX, last.clientY)) ? addMenu(last.clientX, last.clientY, { id, out }) : undefined;
      const [from, to] = out ? [id, other] : [other, id];
      let refused;
      change((flow) => (refused = connect(flow, from, to)));
      if (refused) toast(refused);
    },
  });
}

function pan(event) {
  const { x, y } = view;
  canvas.classList.add("panning");
  follow(event, {
    move: (dx, dy) => fingers.size < 2 && look({ ...view, x: x + dx, y: y + dy }),
    end(dragged) {
      canvas.classList.remove("panning");
      if (!dragged && (app.selected.size || app.line)) select([]);
    },
  });
}

function pickArea(event) {
  const area = canvas.getBoundingClientRect();
  const [x0, y0] = [event.clientX, event.clientY];
  let box = null;
  follow(event, {
    move(x, y) {
      const [left, top] = [Math.min(x0, x0 + x), Math.min(y0, y0 + y)];
      marquee.hidden = false;
      Object.assign(marquee.style, { left: `${left - area.left}px`, top: `${top - area.top}px`, width: `${Math.abs(x)}px`, height: `${Math.abs(y)}px` });
      const [wx, wy] = at(left, top);
      box = { x: wx, y: wy, w: Math.abs(x) / view.z, h: Math.abs(y) / view.z };
    },
    end() {
      marquee.hidden = true;
      if (!box) return;
      const touched = [...boxes].filter(([, b]) => b.x < box.x + box.w && b.x + b.w > box.x && b.y < box.y + box.h && b.y + b.h > box.y);
      select(touched.map(([id]) => id));
    },
  });
}

/** Fingers on the canvas, to zoom with two of them. */
const fingers = new Map();
let apart = 0;

canvas.addEventListener("pointerdown", (event) => {
  if (event.target.closest(".float")) return;
  if (event.pointerType === "touch") fingers.set(event.pointerId, event);
  if (fingers.size === 2) apart = 0;
  if (event.button !== 0 || !app.flow || fingers.size > 1) return;
  const node = event.target.closest(".node");
  const wire = event.target.closest(".wire");
  const port = event.target.closest(".port");
  if (node || wire) event.preventDefault();
  if (port) drawLine(event, node.dataset.id, port.classList.contains("out"));
  else if (event.target.closest(".resize")) resize(event, node.dataset.id);
  else if (node) {
    node.focus({ preventScroll: true });
    dragCards(event, node.dataset.id);
  } else if (wire) selectLine({ from: wire.dataset.from, to: wire.dataset.to });
  else if (event.shiftKey) pickArea(event);
  else pan(event);
});
addEventListener("pointermove", (event) => {
  if (!fingers.has(event.pointerId)) return;
  fingers.set(event.pointerId, event);
  if (fingers.size !== 2) return;
  const [a, b] = [...fingers.values()];
  const now = Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);
  if (apart) zoom(now / apart, (a.clientX + b.clientX) / 2, (a.clientY + b.clientY) / 2);
  apart = now;
});
for (const type of ["pointerup", "pointercancel"]) addEventListener(type, (event) => fingers.delete(event.pointerId));

canvas.addEventListener("wheel", (event) => {
  if (event.target.closest(".float")) return;
  event.preventDefault();
  if (event.ctrlKey || event.metaKey) zoom(Math.exp(-event.deltaY / 300), event.clientX, event.clientY);
  else look({ ...view, x: view.x - event.deltaX, y: view.y - event.deltaY });
}, { passive: false });

canvas.addEventListener("dblclick", (event) => {
  if (app.flow && !event.target.closest(".node, .float, .wire")) addMenu(event.clientX, event.clientY);
});

canvas.addEventListener("contextmenu", (event) => {
  if (event.target.closest(".float") || !app.flow) return;
  event.preventDefault();
  const node = event.target.closest(".node");
  if (!node) return addMenu(event.clientX, event.clientY);
  if (!app.selected.has(node.dataset.id)) select([node.dataset.id]);
  openMenu(event.clientX, event.clientY, "Card", [
    { label: "Duplicate", icon: icon("copy"), key: "Ctrl D", act: duplicate },
    { label: "Put in a group", icon: icon("group"), key: "G", act: group },
    null,
    { label: "Delete", icon: icon("trash"), key: "Del", danger: true, act: remove },
  ]);
});

canvas.addEventListener("focusin", (event) => {
  // Moving through the cards with Tab brings them into view
  if (event.target.matches(".node:focus-visible")) showCard(event.target.dataset.id);
});

/** Where a card dropped from the list would land, or null outside the canvas. */
export function dropSpot(x, y) {
  const area = canvas.getBoundingClientRect();
  return x > area.left && x < area.right && y > area.top && y < area.bottom ? at(x, y) : null;
}
