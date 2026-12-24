// The left side: the agents, the plan and log of the one on screen, its branch, and More.

import { h, stateMark } from "/dom.js";
import { chosen, state } from "./store.js";
import { changes } from "./text.js";
import { ago, count, currentStep, dollars, doneSteps, isQuiet, isResting, lines, markOf, planOf, progressOf, time, tokens, waitingSteps, wordOf } from "./words.js";

/** Under this width the two sides are below each other. The same number is in page.css. */
export const narrow = matchMedia("(max-width: 719px)");
/** How many lines of the log are shown at first. */
const LINES = 8;

export const plusMinus = ({ plus, minus }) => h("span", { class: "sum" }, h("i", { class: "plus" }, `+${plus}`), " ", h("i", { class: "minus" }, `-${minus}`));

export function bar(percent, name, failed = false) {
  return h("progress", { max: "100", value: String(percent), "aria-label": name, class: failed ? "failed" : "" });
}

export const button = (words, what, more = {}) => h("button", { type: "button", class: "button small", "data-do": what, ...more }, words);

export function head() {
  const agent = chosen();
  if (!agent) return [h("h1", {}, "Agents")];
  const percent = progressOf(agent);
  const others = state.agents.filter((one) => one !== agent && (one.asks.length || one.news));
  return [
    h(
      "div",
      { class: "row" },
      h("select", { id: "agents", "aria-label": "Agent", class: "agents" }, state.agents.map((one) => h("option", { value: one.id }, one.title))),
      h("span", { class: `state ${markOf(agent)}` }, stateMark(markOf(agent)), wordOf(agent)),
    ),
    h(
      "div",
      { class: "row muted small" },
      percent !== null && bar(percent, "Steps done", agent.status === "failed"),
      percent !== null && h("span", {}, `${percent}%`),
      h("span", { title: "Time it has worked" }, time(agent.worked)),
      h("span", { title: "Added up over all messages" }, tokens(agent.tokens)),
      agent.cost > 0 && h("span", { title: `An estimate made by Claude's program. The limit is ${dollars(agent.limit)}.` }, dollars(agent.cost)),
    ),
    others.map((one) => {
      const needs = one.asks.length > 0;
      return h("button", { type: "button", class: `notice ${needs ? "blocked" : ""}`, "data-key": one.id, "data-do": "pick", "data-id": one.id }, stateMark(markOf(one)), needs ? `${one.title} needs you` : `News from ${one.title}`);
    }),
  ];
}

export function plan() {
  const agent = chosen();
  if (!agent) return [h("p", { class: "muted" }, "Each agent works on this server and keeps going when you close the page. Its plan, its log and its branch are shown here.")];
  const open = openedStep(agent);
  return [
    !agent.steps.length && h("p", { class: "muted", "data-key": "none" }, agent.live ? "It has not made a plan yet." : "It has no plan."),
    agent.steps.map((step) => [stepRow(step, step.id === open), step.id === open && stepMore(agent, step)]),
    log(agent),
  ];
}

/** The step the person opened, or else the one the agent is on. */
const openedStep = (agent) => state.opened.get(agent.id) ?? currentStep(agent)?.id;

function stepRow(step, open) {
  if (step.status === "skipped") {
    return h("div", { class: "step skipped", "data-key": step.id }, stateMark("cancelled"), h("span", {}, step.title, h("small", {}, "Skipped")), button("Put back", "skip", { "data-id": step.id, "data-on": "" }));
  }
  const changed = step.files.length > 0 && !open;
  return h(
    "button",
    { type: "button", class: `step ${step.status}`, "data-key": step.id, "data-do": "step", "data-id": step.id, "aria-expanded": String(open) },
    stateMark(step.status),
    h("span", {}, step.title, changed && h("small", {}, count(step.files.length, "file"), " ", plusMinus(lines(step.files)))),
    step.status === "running" && step.progress !== null && h("em", {}, `${step.progress}%`),
  );
}

function stepMore(agent, step) {
  const waiting = waitingSteps(agent);
  const at = waiting.indexOf(step);
  const says = [
    step.goal && `Done when: ${step.goal}`,
    step.note,
    step.by === "person" && "Added by you.",
    agent.branch?.merged && step.end ? `Merged into ${agent.branch.base}.` : step.end && "Committed to the branch.",
    step.status === "done" && !step.files.length && "No files changed.",
  ].filter(Boolean);
  const move = (words, how, off) => button(words, "move", { "data-id": step.id, "data-how": how, disabled: off });
  return h(
    "div",
    { class: "more", "data-key": `more-${step.id}` },
    says.map((words) => h("p", {}, words)),
    step.files.map((file) => {
      const shown = state.file?.path === file.path && state.file.step === step.id;
      return [
        h("button", { type: "button", class: "file", "data-key": `file-${file.path}`, "data-do": "file", "data-id": step.id, "data-path": file.path, "aria-pressed": String(shown) }, h("code", {}, file.path), plusMinus(file)),
        shown && narrow.matches && h("div", { class: "code", "data-key": "diff" }, h("pre", { tabindex: "0" }, changes(state.file.diff))),
      ];
    }),
    at >= 0 && h("div", { class: "row" }, move("Move up", "up", at === 0), move("Move down", "down", at === waiting.length - 1), button("Skip", "skip", { "data-id": step.id, "data-on": "1" })),
  );
}

function log(agent) {
  const whole = state.log?.agent === agent.id;
  const all = whole ? state.log.lines : agent.log;
  if (!all.length) return null;
  const two = (n) => String(n).padStart(2, "0");
  const clock = (t) => `${two(new Date(t).getHours())}:${two(new Date(t).getMinutes())}`;
  const shown = (whole ? all : all.slice(-LINES)).toReversed();
  return h(
    "div",
    { "data-key": "log" },
    h("div", { class: "log", role: "group", "aria-label": "Log" }, shown.map((line) => h("p", { class: line.level }, h("time", {}, clock(line.t)), h("span", {}, line.text)))),
    (whole || all.length > LINES) && h("button", { type: "button", class: "quiet", "data-do": whole ? "log-less" : "log-all" }, whole ? "Show fewer lines" : "Show the whole log"),
  );
}

export function branch() {
  const agent = chosen();
  const its = agent?.branch;
  if (!its) return [];
  if (state.sure) {
    return [h("p", {}, `Merge ${count(its.commits, "commit")} into `, h("code", {}, its.base), "?"), h("div", { class: "row" }, button("Cancel", "unsure"), button("Merge", "merge", { class: "button small main" }))];
  }
  const finished = isResting(agent) && agent.status !== "paused";
  const says = its.merged
    ? `Merged into ${its.base}.`
    : its.conflicts.length
      ? `Nothing was merged. These files were changed on both sides: ${its.conflicts.join(", ")}.`
      : !finished
        ? "You can merge when the agent has finished."
        : its.commits
          ? "Finished. Look through the files, then merge."
          : "Nothing has been committed yet.";
  return [
    h("p", { class: "row" }, h("span", { class: "muted" }, "Branch"), h("code", {}, its.name), its.files.length > 0 && h("span", { class: "end" }, count(its.files.length, "file"), " ", plusMinus(lines(its.files)))),
    h("p", { class: its.conflicts.length ? "bad" : "muted" }, says),
    h(
      "div",
      { class: "row" },
      button("Copy checkout command", "checkout"),
      its.conflicts.length > 0 && button("Ask the agent to solve it", "conflict"),
      !its.merged && button(`Merge into ${its.base}`, "sure", { disabled: !finished || !its.commits }),
    ),
  ];
}

export function foot(now) {
  const agent = chosen();
  const says = state.lost ? "Connection lost. Trying again." : !agent ? "" : isQuiet(agent, now) ? `Stalled: no sign for ${time(now - agent.heard)}` : agent.live && agent.doing ? `${agent.doing}, ${time(now - agent.doing_since)}` : `Updated ${ago(now - agent.changed)}`;
  const item = (words, what, about) => h("button", { type: "button", role: "menuitem", "data-do": what }, words, about && h("small", {}, about));
  return [
    h("span", { class: state.lost || (agent && isQuiet(agent, now)) ? "bad" : "" }, says),
    h("button", { type: "button", class: "button small", "data-do": "menu", "aria-expanded": String(state.menu), "aria-haspopup": "menu" }, "More"),
    state.menu &&
      h(
        "div",
        { class: "menu", role: "menu" },
        agent && item("Rename this agent", "rename"),
        agent && item("Limits", "limits", `${dollars(agent.limit)}, ${agent.minutes} minutes for a message`),
        agent && item("Remove this agent", "remove"),
        item("Claude API key", "key", state.key ? "Saved on this server" : "Not set"),
        item("Local models", "models", state.locals.length ? count(state.locals.length, "model") : "None yet"),
        item("Commands", "commands", "Work with short text commands"),
      ),
  ];
}

export const allDone = (agent) => planOf(agent).length > 0 && doneSteps(agent).length === planOf(agent).length;
