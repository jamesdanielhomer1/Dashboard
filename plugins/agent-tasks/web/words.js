// What the page says about an agent: its state, its time, its plan. Only words and numbers,
// no page elements, so `node --test` can check it.

/** An agent that gives no sign for this long may be stuck. */
const QUIET = 5 * 60_000;

/** For each state of an agent: the mark, its word, and the line above the chat. */
const STATES = {
  running: ["running", "Running", "Working"],
  blocked: ["blocked", "Needs you", "Waiting for your answer"],
  paused: ["queued", "Paused", "Paused"],
  ready: ["queued", "Ready", "Ready for your next message"],
  done: ["done", "Done", "Finished"],
  failed: ["failed", "Failed", "Stopped with an error"],
};

export const markOf = (agent) => STATES[agent.status][0];
export const wordOf = (agent) => STATES[agent.status][1];

export const isBusy = (agent) => agent.live;
export const isResting = (agent) => !agent.live && ["paused", "ready", "done", "failed"].includes(agent.status);
export const isQuiet = (agent, now) => agent.status === "running" && now - Math.max(agent.heard, agent.doing_since) > QUIET;

export const planOf = (agent) => agent.steps.filter((step) => step.status !== "skipped");
export const waitingSteps = (agent) => agent.steps.filter((step) => step.status === "queued");
export const doneSteps = (agent) => agent.steps.filter((step) => step.status === "done");

/** The step an agent is on: the one that runs, or else the next one. */
export function currentStep(agent) {
  if (agent.status === "done") return null;
  return agent.steps.find((step) => step.status === "running") ?? waitingSteps(agent)[0] ?? null;
}

/** Finished steps out of all steps in its own plan. Null without a plan. */
export function progressOf(agent) {
  const plan = planOf(agent);
  return plan.length ? Math.round((doneSteps(agent).length / plan.length) * 100) : null;
}

/** One line on what it is doing. */
export function headline(agent, now) {
  if (agent.stopping) return "Stopping";
  if (isQuiet(agent, now)) return `No word for ${time(now - Math.max(agent.heard, agent.doing_since))}`;
  if (agent.status !== "running") return STATES[agent.status][2];
  const plan = planOf(agent);
  const at = plan.findIndex((step) => step.status === "running");
  return at < 0 ? "Working" : `Working on step ${at + 1} of ${plan.length}`;
}

/** "12s", "4m", "2h 5m", "3d 1h" */
export function time(ms) {
  const seconds = Math.max(0, Math.round(ms / 1000));
  const [days, hours, minutes] = [Math.floor(seconds / 86_400), Math.floor(seconds / 3600) % 24, Math.floor(seconds / 60) % 60];
  if (days) return `${days}d ${hours}h`;
  if (hours) return `${hours}h ${minutes}m`;
  return minutes ? `${minutes}m` : `${seconds}s`;
}

export const ago = (ms) => (ms < 5000 ? "just now" : `${time(ms)} ago`);

export const count = (n, one) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** "940 tokens", "148k tokens", "1.2M tokens" */
export function tokens({ input, output }) {
  const n = input + output;
  if (n < 1000) return `${n} tokens`;
  return n < 999_500 ? `${Math.round(n / 1000)}k tokens` : `${(n / 1_000_000).toFixed(1)}M tokens`;
}

export const dollars = (cost) => (cost > 0 && cost < 0.01 ? "under $0.01" : `$${cost.toFixed(2)}`);

/** Adds up lines over files. */
export const lines = (files) => files.reduce((sum, file) => ({ plus: sum.plus + file.plus, minus: sum.minus + file.minus }), { plus: 0, minus: 0 });

export const LEVELS = { low: "Low", medium: "Medium", high: "High", xhigh: "Extra high", max: "Max" };

const LOCAL = "local:";
export const isLocal = (model) => model.startsWith(LOCAL);
export const localName = (model) => model.slice(LOCAL.length);
export const localId = (name) => LOCAL + name;

/** The model, effort and thinking that were used for an answer. */
export function sentWith(choice, models, locals) {
  if (isLocal(choice.model)) {
    const name = localName(choice.model);
    const thinks = locals.find((model) => model.name === name)?.think;
    return thinks ? `${name}, thinking ${choice.thinking ? "on" : "off"}` : name;
  }
  const name = models.find((model) => model.id === choice.model)?.name ?? choice.model;
  return `${name}, ${(LEVELS[choice.effort] ?? choice.effort).toLowerCase()} effort`;
}

/** What still needs an answer first, as { ask, question, index } or null. */
export function firstNeed(agent) {
  const ask = agent.asks[0];
  if (!ask) return null;
  if (ask.need.permission) return { ask, permission: ask.need.permission };
  const index = Math.max(0, ask.need.questions.findIndex((question) => question.answer === null));
  return { ask, question: ask.need.questions[index], index };
}

/** Text that reads like a question back to the agent, not like an answer to it. */
export const readsLikeQuestion = (text) => /\?\s*$|^(why|what|how|when|where|who|which|can|could|should|would|do|does|did|is|are|explain|tell me|show me)\b/i.test(text.trim());

/** Ready messages about what is going on. They are fixed, so showing them costs nothing. */
export function suggestions(agent) {
  if (agent.status === "blocked") return [["What does each answer lead to?", "Before you choose"], ["What have you done so far?", "Finished, under way and still to come"]];
  if (agent.status === "done") return [["What should I check before I use this?", "The riskiest part first"], ["Explain what you changed and why", "Every step and what came of it"]];
  return [["What are you doing right now?", "This step, and what comes next"], ["What have you done so far?", "Finished, under way and still to come"]];
}
