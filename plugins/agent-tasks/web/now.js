// The opening view: what the agent does right now, what it writes, and what is done.

import { h, stateMark } from "/dom.js";
import { bar, plusMinus } from "./side.js";
import { chosen, followFile, state } from "./store.js";
import { changes } from "./text.js";
import { count, currentStep, doneSteps, lines, markOf, planOf, suggestions, time, waitingSteps } from "./words.js";

/** The newest lines of a file that fit in the opening view. */
const NEWEST = 8;

const fact = (name, ...what) => h("div", {}, h("dt", {}, name), h("dd", {}, what));

export function now() {
  const agent = chosen();
  if (!agent) return [];
  const step = currentStep(agent);
  followFile(agent, step?.status === "running" ? step : null);
  const results = doneSteps(agent).filter((one) => one.note);
  const writing = state.writing?.diff ? state.writing : null;
  return [
    h("div", { class: "card now", "data-key": "now" }, agent.status === "done" ? finished(agent) : working(agent, step)),
    h(
      "div",
      { class: "two", "data-key": "two" },
      writing &&
        h(
          "section",
          { "data-key": "writing" },
          h("h3", {}, agent.live ? "Being written now" : "Written so far"),
          h("button", { type: "button", class: "code newest", "data-do": "file", "data-id": step.id, "data-path": writing.path }, h("header", {}, h("span", {}, writing.path), plusMinus(step.files.find((file) => file.path === writing.path) ?? { plus: 0, minus: 0 })), h("pre", {}, changes(writing.diff, NEWEST))),
        ),
      results.length > 0 &&
        h(
          "section",
          { "data-key": "results" },
          h("h3", {}, agent.status === "done" ? "What was done" : "Done so far"),
          h("ul", { class: "results" }, results.map((one) => h("li", {}, stateMark("done"), h("div", {}, h("b", {}, one.title), h("p", { class: "muted" }, one.note))))),
        ),
    ),
    h(
      "section",
      { "data-key": "ask" },
      h("h3", {}, "Ask about this"),
      suggestions(agent).map(([words, about]) => h("button", { type: "button", class: "suggestion", "data-do": "suggest", "data-text": words }, words, h("small", {}, about))),
    ),
  ];
}

function working(agent, step) {
  const next = waitingSteps(agent).find((one) => one !== step);
  const running = step?.status === "running";
  const says = {
    blocked: "It cannot go on until you answer, below.",
    paused: "Nothing runs until you say continue.",
    failed: agent.log.at(-1)?.text ?? "It stopped with an error.",
    ready: agent.summary || "It has said what it had to say. Send a message to go on.",
  }[agent.status];
  return [
    stateMark(markOf(agent)),
    h(
      "div",
      {},
      h("div", { class: "row" }, h("h2", {}, step?.title ?? agent.title), running && step.progress !== null && h("span", { class: "end" }, `${step.progress}%`)),
      h("p", {}, says ?? (step?.about || agent.doing || "Getting ready.")),
      says && running && step.about && h("p", { class: "muted" }, step.about),
      running && step.progress !== null && bar(step.progress, "This step"),
      h(
        "dl",
        { class: "facts" },
        step?.goal && fact("Done when", step.goal),
        step?.files.length > 0 && fact("Changing", `${count(step.files.length, "file")} `, plusMinus(lines(step.files))),
        step && fact("Next", next ? next.title : "Nothing, this is the last step"),
      ),
    ),
  ];
}

function finished(agent) {
  const plan = planOf(agent);
  return [
    stateMark("done"),
    h(
      "div",
      {},
      h("h2", {}, agent.title),
      h("p", {}, agent.summary || "It is done."),
      h("dl", { class: "facts" }, plan.length > 0 && fact("Steps", `${doneSteps(agent).length} of ${plan.length} done`), fact("Worked for", time(agent.worked)), agent.branch?.files.length > 0 && fact("Changed", `${count(agent.branch.files.length, "file")} `, plusMinus(lines(agent.branch.files)))),
    ),
  ];
}
