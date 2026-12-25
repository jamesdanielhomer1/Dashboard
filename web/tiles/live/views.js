// What each kind of live tile shows, made from what was sent to it. Everything that was sent is
// shown as text. The kinds and their fields are in crates/mainlib/src/web/live/kinds.rs.

import { h, stateMark } from "../../dom.js";
import { share } from "../../facts.js";
import { clock, duration } from "../../format.js";
import { spark } from "../../plot.js";

const MARKED = { running: "ok", done: "ok", blocked: "warning", failed: "critical" };
const STATES = ["queued", "running", "blocked", "done", "failed", "cancelled"];
const CURRENCIES = { USD: "$", EUR: "€", GBP: "£" };

/** The shape for a state, which screen readers get as a word. */
const mark = (state) => {
  const known = STATES.includes(state) ? state : "queued";
  return h("span", { class: "mark", "data-level": MARKED[known], role: "img", "aria-label": known }, stateMark(known));
};
const words = (value) => (value === null || value === undefined ? "" : String(value));
const row = (state, text, after, before) => h("li", {}, before, mark(state), h("span", {}, text), after);
const bad = (data) => (data.status === "failed" ? "critical" : "ok");

const log = (lines, who) =>
  h("div", { class: "log" }, (lines ?? []).map((line) => h("div", { class: { error: "error", warn: "caution" }[line.level] }, h("time", {}, clock(line.at)), " ", who && line.agent && [h("em", {}, line.agent), " "], h("span", {}, line.text))));

/** What an agent works on, how far it is, and its questions. `answer(question, option)` sends an answer. */
export function agent(data, { began, ended }, now, answer) {
  const tasks = data.tasks ?? [];
  const inside = (id) => tasks.filter((task) => task.parent === id);
  const top = tasks.filter((task) => !task.parent || !tasks.some((one) => one.id === task.parent));
  const { usage } = data;
  const seen = new Set();
  const draw = (task, depth) => {
    // A task that is inside itself is only shown once.
    if (seen.has(task.id) || depth > 6) return [];
    seen.add(task.id);
    const el = row(task.status, [words(task.title ?? task.id), task.detail && h("small", {}, words(task.detail))], h("em", {}, task.status === "running" && task.progress !== undefined ? `${task.progress}%` : words(task.agent)));
    el.classList.add(STATES.includes(task.status) ? task.status : "queued");
    el.style.setProperty("--depth", depth);
    return [el, ...inside(task.id).flatMap((one) => draw(one, depth + 1))];
  };
  const open = (data.questions ?? []).filter((question) => question.answer === undefined);
  const percent = progressOf(data);
  const costs = usage && [typeof usage.tokens === "number" && `${Math.round(usage.tokens / 1000)}k tokens`, typeof usage.cost === "number" && `${CURRENCIES[usage.currency] ?? "$"}${usage.cost.toFixed(2)}`].filter(Boolean).join(", ");
  return [
    h("div", { class: "about" }, h("div", {}, h("strong", {}, words(data.title)), h("p", { class: "muted" }, words(data.summary))), h("div", { class: "side" }, h("b", { class: `word ${MARKED[data.status] ?? ""}` }, words(data.status)), h("span", {}, duration((ended ?? now) - began)))),
    h("div", { class: "far" }, share(percent, bad(data)), h("span", {}, `${percent.toFixed(0)}%`), costs && h("span", { class: "muted" }, costs)),
    ...open.map((question) =>
      h("div", { class: "asks" }, h("p", {}, question.agent && [h("b", {}, words(question.agent)), " asks: "], words(question.text)), h("div", {}, (question.options ?? []).map((option, i) => h("button", { class: `button ${i ? "" : "main"}`, "data-key": `${question.id} ${i}`, onclick: () => answer(question.id, i) }, words(option))))),
    ),
    h("div", { class: "work" }, h("ul", { class: "steps" }, top.flatMap((task) => draw(task, 0))), h("div", {}, h("ul", { class: "crew" }, (data.agents ?? []).map((one) => row(one.status, [h("b", {}, words(one.name ?? one.id)), h("small", {}, words(one.activity ?? one.status))]))), log((data.log ?? []).slice(-40).reverse(), true))),
  ];
}

/** How far an agent is: what it says, or how many of the smallest tasks are done. */
export function progressOf({ progress, tasks = [] }) {
  if (typeof progress === "number") return progress;
  const last = tasks.filter((task) => !tasks.some((one) => one.parent === task.id));
  return last.length ? last.reduce((sum, task) => sum + (task.status === "done" ? 100 : (task.progress ?? 0)), 0) / last.length : 0;
}

const big = (value, unit) => h("p", {}, h("span", { class: "big" }, value), unit && h("span", { class: "muted" }, ` ${words(unit)}`));
const list = (items, one) => h("ul", { class: "rows" }, (items ?? []).map(one));

export const VIEWS = {
  text: (data) => h("p", { class: "said" }, words(data.text)),
  number: (data) => [big(data.value === undefined ? "–" : data.value.toLocaleString(), data.unit), h("p", { class: "muted" }, words(data.change))],
  progress(data) {
    const percent = ((data.value ?? 0) / (data.max || 100)) * 100;
    return [big(`${percent.toFixed(0)}%`), share(percent, bad(data)), h("p", { class: "muted" }, words(data.text))];
  },
  status: (data) => list(data.items, (item) => row(item.status, words(item.label ?? item.id), h("span", { class: "muted" }, words(item.status)))),
  table: (data) =>
    h(
      "table",
      {},
      h("thead", {}, h("tr", {}, (data.columns ?? []).map((name) => h("th", {}, words(name))))),
      h("tbody", {}, (data.rows ?? []).map(({ cells = [], status }) => h("tr", {}, cells.map((cell, i) => h("td", {}, i || !status ? words(cell) : h("span", { class: "named" }, mark(status), h("span", {}, words(cell)))))))),
    ),
  chart(data) {
    const points = data.points ?? [];
    const line = h("canvas", { class: "spark", role: "img", "aria-label": `${points.length} values, the last is ${points.at(-1) ?? "unknown"}` });
    requestAnimationFrame(() => line.isConnected && spark(line, points, { colour: "--line1" }));
    return [big(words(points.at(-1) ?? "–"), data.unit), line];
  },
  log: (data) => log(data.log),
  checklist: (data) => list(data.items, (item) => row(item.done === true ? "done" : "queued", h("span", { class: item.done === true ? "muted" : "" }, words(item.text)))),
  timeline: (data) => list(data.events, (event) => row(event.status, words(event.text), null, h("time", { class: "muted" }, words(event.when)))),
};

/** Addresses that a link may have. Anything else could run something. */
export const isPage = (url) => /^https?:\/\/[^/]/i.test(url ?? "");
