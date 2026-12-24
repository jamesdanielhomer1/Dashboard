// The workflow as YAML beside the canvas. Both change together.

import { h } from "/dom.js";
import { button } from "./parts.js";
import { app, redraw, typed } from "./state.js";

const WAIT = 400;
let timer;
/** Whether something is typed that the canvas does not show yet. */
let ahead = false;

const numbers = h("div", { class: "numbers", "aria-hidden": "true" });
const box = h("textarea", { class: "code", spellcheck: "false", autocapitalize: "off", autocomplete: "off", wrap: "off", "aria-label": "Workflow as YAML", "aria-describedby": "yaml-says" });
const says = h("p", { class: "muted", id: "yaml-says", role: "status" });
const giveUp = button("Undo my typing", "undo", () => {
  clearTimeout(timer);
  ahead = false;
  drawYaml();
});
export const yaml = h("section", { class: "yaml-side", "aria-label": "YAML" }, h("header", {}, h("h2", {}, "Workflow as YAML"), button("", "x", toggleYaml, "quiet", "Close YAML")), h("div", { class: "paper" }, numbers, box), h("div", { class: "says-line" }, says, giveUp));

function show(mistake) {
  says.className = mistake ? "bad" : "muted";
  says.textContent = mistake ? `${mistake.line ? `Line ${mistake.line}: ` : ""}${mistake.text}` : "Changes show on the canvas as you type.";
  giveUp.hidden = !(mistake && ahead);
  const count = box.value.split("\n").length;
  numbers.replaceChildren(...Array.from({ length: count }, (_, i) => h("span", { class: mistake?.line === i + 1 ? "bad" : "" }, String(i + 1))));
  numbers.scrollTop = box.scrollTop;
}

box.addEventListener("input", () => {
  ahead = true;
  show(null);
  clearTimeout(timer);
  timer = setTimeout(async () => {
    const text = box.value;
    const mistake = await typed(text);
    if (box.value !== text) return;
    if (!mistake) ahead = false;
    show(mistake);
  }, WAIT);
});
box.addEventListener("scroll", () => (numbers.scrollTop = box.scrollTop));
box.addEventListener("keydown", (event) => {
  if (event.key !== "Tab" || event.shiftKey) return;
  event.preventDefault();
  box.setRangeText("  ", box.selectionStart, box.selectionEnd, "end");
  box.dispatchEvent(new Event("input"));
});

export function toggleYaml() {
  document.body.classList.toggle("with-yaml");
  redraw();
  if (document.body.classList.contains("with-yaml")) box.focus({ preventScroll: true });
}

let shownFile;
export function drawYaml() {
  if (!document.body.classList.contains("with-yaml") && app.flow) return;
  if (shownFile !== app.file) ahead = false;
  shownFile = app.file;
  if (ahead) return;
  const text = app.file?.text ?? "";
  if (box.value !== text) box.value = text;
  show(app.file?.problem ?? null);
}
