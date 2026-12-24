// Starts the page and puts its parts together.

import { dashboard } from "/kit.js";
import { h, openDialog } from "/dom.js";
import { activity, drawActivity, showTab } from "./activity.js";
import { add, addMenu, canvas, copy, drawCanvas, dropSpot, duplicate, group, nudge, onZoom, paste, remove, showAll, showCard, zoom } from "./canvas.js";
import { details, drawDetails } from "./details.js";
import { icon, kindIcon, typeIcon } from "./icons.js";
import { inputs, isOver, put, find, waitsFor } from "./model.js";
import { button } from "./parts.js";
import { app, canRedo, canUndo, change, closeRun, draft, listen, loadList, onChange, open, openFirst, redo, redraw, runDo, select, titleOf, undo } from "./state.js";
import { drawTop, run, showKeys, startSearch, top } from "./top.js";
import { drawYaml, toggleYaml, yaml } from "./yaml.js";

const NARROW = matchMedia("(max-width: 900px)");
let side = !NARROW.matches;

/* ---- The list of cards at the left ---- */

const KINDS = [
  ["ai", "AI steps", "An agent does these. They need the Agents plugin."],
  ["human", "Human steps", "The run waits here until a person answers."],
  ["system", "System steps", "These work on the server, with your rights."],
  ["data", "Data", "What one step hands to the next."],
  ["touchpoint", "Touchpoints", "Start a run, or tell you how it went."],
];
const palette = h("nav", { class: "palette wf-box", "aria-label": "Add to the canvas" });
const list = h("section", { class: "float list", hidden: true });
let openKind = null;

function drawPalette() {
  const kind = (id, words, picture) => button("", null, () => showList(openKind === id ? null : id), "quiet", words);
  const buttons = KINDS.map(([id, words]) => {
    const el = kind(id, words);
    el.append(kindIcon(id));
    el.setAttribute("aria-expanded", openKind === id);
    return el;
  });
  const controls = kind("controls", "Controls");
  controls.append(icon("sliders"));
  controls.setAttribute("aria-expanded", openKind === "controls");
  const area = (name) => button("", name, () => add(app.types.get(name)), "quiet", app.types.get(name).label);
  palette.replaceChildren(...buttons, h("hr"), controls, h("hr"), area("note"), area("group"));
}

function showList(id) {
  openKind = id;
  list.hidden = !id;
  drawPalette();
  if (!id) return;
  const row = (words, about, picture, kind, act, type) => {
    const el = h("button", { class: `step ${kind}`, onclick: act }, h("span", { class: "mark" }, picture), h("span", {}, words, h("small", {}, about)));
    if (type) el.addEventListener("pointerdown", (event) => dragNew(event, type));
    return el;
  };
  const known = KINDS.find(([kind]) => kind === id);
  const [title, about, rows] = known
    ? [known[1], known[2], [...app.types.values()].filter((type) => type.kind === id).map((type) => row(type.label, type.missing ? `${type.about}. Cannot run here: ${type.missing}` : type.about, typeIcon(type), id, () => add(type), type))]
    : ["Controls", "Choose steps on the canvas, then what holds for them.", app.controls.filter((control) => control.works).map((control) => row(control.name, control.about, icon("lock"), "", () => addControl(control.name)))];
  list.replaceChildren(h("header", {}, h("h2", {}, title), button("", "x", () => showList(null), "quiet", "Close")), h("p", { class: "muted" }, about), h("div", { class: "wf-scroll" }, rows));
}

function addControl(name) {
  const steps = app.flow.cards.filter((card) => app.selected.has(card.id) && ["ai", "human", "system"].includes(app.types.get(card.type).kind));
  if (!steps.length) return openDialog("Choose a step first", () => h("p", {}, "Press an AI, human or system step on the canvas, then pick the control."));
  change((flow) => {
    for (const { id } of steps) {
      const card = find(flow, id);
      put(card, "controls", [...new Set([...(card.controls ?? []), name])]);
    }
  });
}

/** Drags a new card from the list onto the canvas. A press without a drag stays a click. */
function dragNew(event, type) {
  if (event.pointerType === "touch") return;
  const start = [event.clientX, event.clientY];
  let ghost = null;
  const move = (now) => {
    if (!ghost && Math.hypot(now.clientX - start[0], now.clientY - start[1]) < 5) return;
    ghost ??= document.body.appendChild(h("div", { class: `ghost-card ${type.kind}` }, type.label));
    Object.assign(ghost.style, { left: `${now.clientX}px`, top: `${now.clientY}px` });
  };
  const end = (last) => {
    removeEventListener("pointermove", move);
    removeEventListener("pointerup", end);
    removeEventListener("pointercancel", end);
    if (!ghost) return;
    ghost.remove();
    const over = list.contains(document.elementFromPoint(last.clientX, last.clientY));
    const spot = last.type === "pointerup" && !over && dropSpot(last.clientX, last.clientY);
    if (spot) add(type, spot);
    // The click that follows a drag must not add a second one
    addEventListener("click", (click) => click.stopPropagation(), { capture: true, once: true });
    setTimeout(() => dispatchEvent(new Event("click")), 0);
  };
  addEventListener("pointermove", move);
  addEventListener("pointerup", end);
  addEventListener("pointercancel", end);
}

/* ---- On the canvas ---- */

const percent = h("button", { class: "button quiet percent", title: "Zoom to 100%", onclick: () => zoom(1) });
const [undoButton, redoButton] = [button("", "undo", undo, "quiet", "Undo"), button("", "redo", redo, "quiet", "Redo")];
const lineUp = async () => {
  if (!app.flow?.cards.length) return;
  await draft({ tidy: true });
  showAll();
};
const zoomBar = h("div", { class: "float zoom-bar" }, button("", "minus", () => zoom(1 / 1.2), "quiet", "Zoom out"), percent, button("", "plus", () => zoom(1.2), "quiet", "Zoom in"), button("", "fit", () => showAll(), "quiet", "Show everything"), undoButton, redoButton, button("", "tidy", lineUp, "quiet tidy", "Line up the cards"));
onZoom((z) => (percent.textContent = `${Math.round(z * 100)}%`));

const start = h("section", { class: "float start" }, h("h2", {}, "Start a workflow"), h("p", { class: "muted" }, "Pick a card type at the left, or double-click the canvas. Connect cards by dragging from the round end of one to another."), h("p", { class: "muted" }, "It is saved as a YAML file of yours, which you and your agents can also edit by hand."));
const notice = h("p", { class: "float notice", role: "alert", hidden: true });
const runBar = h("div", { class: "float run-bar", role: "status", hidden: true });

function answerText(card, step) {
  const edit = card.type === "edit";
  const box = h("textarea", { class: "input", rows: edit ? 14 : 5, "aria-label": titleOf(card) });
  box.value = edit ? step.result || inputs(app.run, card.id).map(({ text }) => text).join("\n\n") : "";
  const send = async (close) => {
    close();
    await runDo("answer", { card: card.id, answer: { text: box.value } });
  };
  openDialog(titleOf(card), (close) => [card.description ? h("p", { class: "muted" }, card.description) : null, box, h("footer", {}, button("Later", null, close), button("Send", null, () => send(close), "main"))].filter(Boolean), { wide: edit });
  box.focus();
}

function drawRunBar() {
  const { run } = app;
  runBar.hidden = !run;
  if (!run) return;
  const steps = run.workflow.cards.filter((card) => run.steps[card.id] && ["ai", "human", "system"].includes(app.types.get(card.type)?.kind));
  const done = steps.filter((card) => run.steps[card.id].state === "done").length;
  const progress = `${done} of ${steps.length} steps done`;
  const [card, ...others] = waitsFor(run);
  const reply = (words, answer, kind) => button(words, null, () => runDo("answer", { card: card.id, answer }), kind);
  let content;
  if (card) {
    const step = run.steps[card.id];
    const more = others.length ? ` (${others.length} more after this)` : "";
    const see = button(titleOf(card), null, () => (select([card.id]), showCard(card.id), !side && toggleSide()), "link-like");
    if (step.state === "unknown") content = [h("span", {}, "The server stopped during ", see, ". Did it work?"), reply("It worked", "it_worked"), reply("Run it again", "again"), reply("Give up", "decline", "danger")];
    else {
      const options = card.settings?.options ?? [];
      const answers = card.type === "approve" ? [reply("Approve", "approve", "main")] : card.type === "choose" ? options.map((text) => reply(text, { text })) : [button("Answer", "pen", () => answerText(card, step), "main")];
      content = [h("span", {}, `Waiting for ${card.who || "you"}: `, see, more), ...answers, reply("Decline", "decline")];
    }
  } else if (run.state === "queued") content = [h("span", {}, "Waits until the run before it is over.")];
  else if (!isOver(run)) content = [h("span", {}, `Running, ${progress}`)];
  else {
    const words = { done: "Finished", failed: "Failed", stopped: "Stopped" }[run.state];
    content = [h("span", { class: run.state === "failed" ? "bad" : "" }, `${words}, ${progress}`), run.state === "done" ? null : button("Go on from there", null, () => runDo("retry")), button("Log", null, () => (showTab("log"), !side && toggleSide())), button("Close", null, closeRun)];
  }
  const focused = [...runBar.querySelectorAll("button")].indexOf(document.activeElement);
  runBar.replaceChildren(...content.filter(Boolean));
  if (focused >= 0) (runBar.querySelectorAll("button")[focused] ?? canvas).focus?.();
}

/* ---- All of it ---- */

const middle = h("div", { class: "duo" }, yaml, canvas);
const column = h("div", { class: "column" }, details, activity);
// On a small screen these tiles lie over the canvas, and over the button that opened them
details.firstChild.append(button("", "x", () => toggleSide(), "quiet close-side", "Close the details"));
const frame = h("div", { class: "frame-all" }, palette, h("section", { class: "wf-box stage", "aria-label": "Workflow" }, top, middle), column);
canvas.append(list, start, notice, zoomBar, runBar);

function toggleSide() {
  side = !side;
  redraw();
}

let shownFile = null;
function draw() {
  frame.classList.toggle("without-side", !side);
  drawTop(side, toggleSide);
  drawCanvas();
  drawDetails();
  drawActivity();
  drawYaml();
  drawRunBar();
  undoButton.disabled = !canUndo();
  redoButton.disabled = !canRedo();
  start.hidden = !app.flow || app.flow.cards.length > 0;
  const broken = app.file?.problem;
  notice.hidden = !(broken || app.unsaved || app.lost);
  notice.textContent = app.lost ? "The Workflow program does not answer. Trying again." : broken ? `This file has a mistake, so the canvas is empty. Line ${broken.line}: ${broken.text}` : `Not saved. ${app.unsaved}`;
  if (broken && !document.body.classList.contains("with-yaml")) document.body.classList.add("with-yaml"), drawYaml();
  if (shownFile !== app.file) {
    shownFile = app.file;
    showAll(true);
  }
}

const KEYS = {
  "/": startSearch,
  y: toggleYaml,
  f: () => showAll(),
  t: lineUp,
  g: group,
  "?": showKeys,
  a() {
    const { left, top, width, height } = canvas.getBoundingClientRect();
    addMenu(left + width / 2, top + height / 3);
  },
  Delete: remove,
  Backspace: remove,
  Escape() {
    if (openKind) showList(null);
    else if (side && NARROW.matches) toggleSide();
    else select([]);
  },
  Enter: () => document.activeElement?.dataset?.id && select([document.activeElement.dataset.id]),
  " ": () => document.activeElement?.dataset?.id && select([document.activeElement.dataset.id], true),
};
const WITH_CTRL = { z: undo, y: redo, d: duplicate, c: copy, v: () => paste(), a: () => (select([]), select(app.flow.cards.map((card) => card.id))) };
const ARROWS = { ArrowLeft: [-10, 0], ArrowRight: [10, 0], ArrowUp: [0, -10], ArrowDown: [0, 10] };

addEventListener("keydown", (event) => {
  if (event.defaultPrevented || event.altKey || !app.flow) return;
  if (event.target.closest?.("input, select, textarea, dialog, .menu-box")) return;
  const ctrl = event.ctrlKey || event.metaKey;
  const name = event.key.length === 1 ? event.key.toLowerCase() : event.key;
  if (ctrl && name === "c" && String(getSelection())) return;
  // Space and Enter press the button that has the focus
  if ((name === " " || name === "Enter") && !event.target.dataset?.id) return;
  let act = ctrl ? WITH_CTRL[name] : KEYS[name];
  if (ctrl && event.shiftKey && name === "z") act = redo;
  if (!ctrl && ARROWS[name] && app.selected.size && !event.target.closest?.(".column, .top-line")) act = () => nudge(...ARROWS[name]);
  if (!act) return;
  event.preventDefault();
  act();
});

async function show({ file, card }) {
  if (file && file !== app.file?.id && !(await open(file))) return;
  if (card && app.flow && find(app.flow, card)) {
    select([card]);
    showCard(card);
  }
}

async function begin() {
  await dashboard.start;
  try {
    await loadList();
    const help = await dashboard.ask({ command: { text: "help" } });
    app.commands = help.commands;
    document.getElementById("page").replaceChildren(frame);
    drawPalette();
    onChange(draw);
    await openFirst();
    listen(show, () => canvas.clientWidth > 0);
    dashboard.opened((what) => show({ file: String(what) }));
    NARROW.addEventListener("change", () => ((side = !NARROW.matches), redraw()));
  } catch (error) {
    document.getElementById("page").replaceChildren(h("div", { class: "no-page", role: "alert" }, h("p", {}, `Workflow cannot be shown. ${error.message}`), error.hint ? h("p", { class: "muted" }, error.hint) : null, h("button", { class: "button", onclick: begin }, "Try again")));
  }
}
begin();
