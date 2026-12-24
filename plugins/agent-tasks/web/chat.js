// The conversation, the question or permission that waits for the person, and the queue.

import { h } from "/dom.js";
import { chosen, state } from "./store.js";
import { changes, format } from "./text.js";
import { button, narrow, plusMinus } from "./side.js";
import { count, firstNeed, sentWith, time } from "./words.js";

/** Finished messages do not change, so each one is built once. */
const built = new WeakMap();

export function messages(list, agent, live = null) {
  const steps = agent?.steps.map((step) => step.id) ?? [];
  const one = (message) => {
    const before = built.get(message);
    if (before?.steps === steps.length) return before.el;
    const el = draw(message, steps, false);
    built.set(message, { el, steps: steps.length });
    return el;
  };
  return [...list.map(one), live && draw(live, steps, true)];
}

function draw(message, steps, live) {
  // A finished element is kept as it is, so it never shares a key with one that still changes
  const key = `${message.id}-${live ? "live" : steps.length}`;
  if (message.from === "person") return h("div", { class: "mine", "data-key": key }, message.parts.map((part) => h("p", {}, part.text)));
  const parts = [];
  // Tools and thoughts that follow each other become one block that can be opened
  for (const part of message.parts) {
    const quiet = part.kind === "thinking" || part.kind === "tool";
    const last = parts[parts.length - 1];
    if (quiet && last?.quiet) last.list.push(part);
    else parts.push({ quiet, list: [part] });
  }
  const show = ({ quiet, list }, at) => {
    if (quiet) return work(list, live && at === parts.length - 1);
    const [part] = list;
    return part.kind === "problem" ? h("p", { class: "message" }, part.text) : format(part.text, steps);
  };
  const by = message.with && !live && [sentWith(message.with, state.models, state.locals), message.took > 0 && time(message.took)].filter(Boolean).join(", ");
  return h("div", { class: "theirs", "data-key": key }, parts.map(show), live && !message.parts.length && h("p", { class: "muted" }, "Starting"), by && h("p", { class: "by" }, by));
}

/** What an agent did between two pieces of text. The newest part is shown while it works. */
function work(list, now) {
  const tools = list.filter((part) => part.kind === "tool");
  const newest = list[list.length - 1];
  const words = now ? (newest.kind === "tool" ? newest.text : "Thinking") : tools.length ? count(tools.length, "action") : "Thought about it";
  return h("details", { class: "work" }, h("summary", {}, words), list.map((part) => h("p", { class: part.kind }, part.text)));
}

export function chat() {
  const agent = chosen();
  const chat = state.chat;
  if (!agent || !chat) return [h("p", { class: "muted" }, "Loading the chat")];
  if (!chat.messages.length && !chat.live) return [h("p", { class: "muted" }, "Nothing has been said in this chat yet. The agent still remembers what came before.")];
  return messages(chat.messages, agent, chat.live);
}

/** A file's changes, in place of the chat. On a narrow screen they open in the plan instead. */
export function fileView() {
  const { file } = state;
  if (!file || narrow.matches) return [];
  const agent = chosen();
  const step = agent?.steps.find((one) => one.id === file.step);
  const change = step?.files.find((one) => one.path === file.path);
  return [
    h("header", { class: "row" }, button("Back", "unfile"), h("code", {}, file.path), change && plusMinus(change), button("Ask for a change", "change", { "data-path": file.path })),
    h("div", { class: "code" }, h("pre", { tabindex: "0" }, file.diff ? changes(file.diff) : "There is nothing to show for this file.")),
  ];
}

/** What waits for the person, and the messages that wait for the agent. */
export function waiting() {
  const agent = chosen();
  if (!agent || state.view === "new") return [];
  const need = firstNeed(agent);
  return [agent.queue.length > 0 && queue(agent), need && (need.permission ? permission(need) : question(need))];
}

function queue(agent) {
  const held = !agent.live && agent.status !== "running";
  return h(
    "div",
    { class: "queue", "data-key": "queue" },
    h("header", { class: "row" }, h("span", {}, `${held ? "On hold" : "Up next"}, ${count(agent.queue.length, "message")}`), held && button("Continue", "continue"), agent.queue.some((item) => !item.answer) && button("Clear", "clear")),
    h("ul", {}, agent.queue.map((item) => h("li", { "data-key": item.id }, h("span", {}, item.text), h("small", { class: "muted" }, sentWith(item.with, state.models, state.locals)), !item.answer && button("Remove", "unqueue", { "data-id": item.id })))),
  );
}

function question({ ask, question, index }) {
  const all = ask.need.questions;
  const answered = all.filter((one) => one.answer !== null).length;
  const option = (choice) => {
    const on = state.ticked.has(choice.label);
    return h("button", { type: "button", class: "button option", "data-do": question.several ? "tick" : "option", "data-text": choice.label, "aria-pressed": question.several ? String(on) : null }, h("span", {}, choice.label), choice.about && h("small", {}, choice.about));
  };
  return h(
    "div",
    { class: "asks", "data-key": `${ask.id}-${index}` },
    all.length > 1 && h("small", { class: "muted" }, `Question ${index + 1} of ${all.length}`),
    h("p", {}, h("b", {}, question.text)),
    h("div", { class: "options" }, question.options.map(option)),
    h("div", { class: "row" }, question.several && button("Send these", "ticked", { disabled: !state.ticked.size }), answered > 0 && button("Send now", "send-now", { title: "Pass on what you have answered so far" }), h("small", { class: "muted" }, "Or type your own answer below.")),
  );
}

function permission({ ask, permission }) {
  return h(
    "div",
    { class: "asks", "data-key": ask.id },
    h("p", {}, h("b", {}, permission.title)),
    permission.detail && h("div", { class: "code" }, h("pre", { tabindex: "0" }, h("code", {}, permission.detail))),
    h("div", { class: "row" }, button("Allow once", "allow", { class: "button small main" }), button(permission.always, "allow-always"), button("Refuse", "refuse")),
  );
}
