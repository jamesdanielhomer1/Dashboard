// What the page knows, and the way it asks the program. Everything on screen is drawn from
// `state`; change it, then call `draw()`.

import { toast } from "/dom.js";
import { dashboard } from "/kit.js";

export const state = {
  /** The answer to `get: everything`, see `everything` in src/office.rs. */
  agents: [],
  models: [],
  efforts: [],
  locals: [],
  locals_problem: null,
  tries: {},
  key: false,
  claude: true,
  install: "",
  limit: 5,
  minutes: 60,

  loaded: false,
  lost: false,
  selected: "",
  /** now: what the agent is doing. chat: the conversation. new: the form for a new agent. */
  view: "now",
  /** The conversation on screen: { agent, id, messages, live }. */
  chat: null,
  /** The step that is open, for each agent. "" means that the person closed it. */
  opened: new Map(),
  /** The changed file on screen: { step, path, diff }. */
  file: null,
  /** The newest lines of what is being written: { key, path, diff }. */
  writing: null,
  /** The whole log of an agent, once asked for: { agent, lines }. */
  log: null,
  /** True while "Merge … into main?" is asked. */
  sure: false,
  menu: false,
  /** Options ticked in a question where several may be chosen. */
  ticked: new Set(),
  /** The form for a new agent. */
  fresh: { folder: "", about: null, problem: "", own_copy: true, limit: "", minutes: "", with: null },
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

export const chosen = () => state.agents.find((agent) => agent.id === state.selected);

const inWords = (error) => [error.message, error.hint].filter(Boolean).join(" ");

/** Asks the program. A refusal is shown to the person and gives null. */
export async function tell(request) {
  try {
    return await dashboard.ask(request);
  } catch (error) {
    toast(inWords(error));
    return null;
  }
}

/** The same, but the words of a refusal go to `say`, in the form it belongs to. */
export async function tellForm(request, say) {
  try {
    return await dashboard.ask(request);
  } catch (error) {
    say(inWords(error));
    return null;
  }
}

/** Something to do with the agent on screen. */
export const act = (what, more = {}) => tell({ do: what, id: state.selected, ...more });

export async function loadChat() {
  const agent = chosen();
  if (!agent) return;
  const answer = await tell({ get: "chat", id: agent.id });
  if (!answer || state.selected !== agent.id) return;
  state.chat = { agent: agent.id, id: answer.chat, messages: answer.messages, live: answer.live };
  draw();
}

export async function loadAll() {
  const answer = await tell({ get: "everything" });
  if (!answer) return false;
  Object.assign(state, answer, { loaded: true, lost: false });
  if (!chosen()) {
    const needs = state.agents.find((agent) => agent.asks.length) ?? state.agents[0];
    state.selected = needs?.id ?? "";
    state.view = needs ? "now" : "new";
  }
  draw();
  await loadChat();
  return true;
}

export function select(id, view = "now") {
  if (!state.agents.some((agent) => agent.id === id)) return;
  if (id !== state.selected) Object.assign(state, { chat: null, writing: null, log: null });
  Object.assign(state, { selected: id, view, file: null, sure: false });
  state.ticked.clear();
  if (chosen().news) act("seen");
  draw();
  loadChat();
}

/** Opens a step on the left. */
export function openStep(id) {
  state.opened.set(state.selected, id);
  draw();
}

/** Shows what changed in a file, in place of the chat. */
export async function openFile(path, step) {
  const agent = state.selected;
  const answer = await tell({ get: "diff", id: agent, path, step });
  if (!answer || state.selected !== agent) return;
  state.file = { path, step, diff: answer.diff };
  draw();
}

export function closeFile() {
  state.file = null;
  draw();
}

/** Keeps the newest lines of the file that is being written, for the opening view. */
export async function followFile(agent, step) {
  const file = step?.files.at(-1);
  const key = file ? [agent.id, step.id, file.path, file.plus, file.minus].join("\n") : "";
  if ((state.writing?.key ?? "") === key) return;
  const before = state.writing;
  state.writing = { key, path: file?.path, diff: before?.path === file?.path ? before?.diff : "" };
  if (!file) return;
  try {
    const { diff } = await dashboard.ask({ get: "diff", id: agent.id, path: file.path, step: step.id });
    if (state.writing.key === key) state.writing.diff = diff;
  } catch {
    // Only an extra: the plan still names the file
  }
  draw();
}

/** Takes in what the program tells. */
export function take({ type, data }) {
  if (type === "again") loadAll();
  else if (type === "lost") state.lost = true;
  else if (type === "gone") {
    state.agents = state.agents.filter((agent) => agent.id !== data.id);
    if (state.selected === data.id) {
      if (state.agents.length) select(state.agents[0].id);
      else Object.assign(state, { selected: "", view: "new", chat: null, file: null });
    }
  } else if (type === "agent") takeAgent(data);
  else if (state.chat?.agent === data?.agent) takeMessage(type, data);
  draw();
}

function takeAgent(agent) {
  const at = state.agents.findIndex((one) => one.id === agent.id);
  const before = state.agents[at];
  if (at < 0) state.agents.unshift(agent);
  else state.agents[at] = agent;
  const seen = agent.id === state.selected && innerWidth > 0;
  if (before && before.status !== agent.status && !seen) {
    const words = { blocked: "needs you", done: "is done", failed: "stopped with an error" }[agent.status];
    if (words) dashboard.notify(`${agent.title} ${words}.`);
  }
  if (agent.id !== state.selected) return;
  if (state.chat && state.chat.id !== agent.chat) loadChat();
  if (seen && agent.news) act("seen");
}

function takeMessage(type, data) {
  const { chat } = state;
  if (type === "live") chat.live = data.message;
  else if (type === "text" && chat.live?.id === data.message) {
    const part = (chat.live.parts[data.at] ??= { kind: data.kind, text: "" });
    part.text += data.add;
  } else if (type === "message" && chat.id === data.chat) {
    if (chat.live?.id === data.message.id) chat.live = null;
    if (!chat.messages.some((message) => message.id === data.message.id)) chat.messages.push(data.message);
  }
}
