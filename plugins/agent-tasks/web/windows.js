// The windows behind More, and the past chats. Each one is a function that opens it.

import { ask, askText, h, openDialog } from "/dom.js";
import { dashboard } from "/kit.js";
import { messages } from "./chat.js";
import { patch } from "./patch.js";
import { button } from "./side.js";
import { act, chosen, select, state, tell, tellForm } from "./store.js";
import { ago, count, dollars, sentWith } from "./words.js";

/** Where the programs that run local models usually listen. */
const RUNNERS = { Ollama: "http://localhost:11434", "LM Studio": "http://localhost:1234", "llama.cpp": "http://localhost:8080", Other: "" };

/** Redraws an open window when something changes on the server. */
const open = new Set();
export const redrawWindows = () => open.forEach((redraw) => redraw());

function keep(dialog, redraw) {
  open.add(redraw);
  dialog.addEventListener("close", () => open.delete(redraw));
  redraw();
}

const field = (label, input, about) => h("div", { class: "field" }, h("label", { for: input.id }, label), input, about && h("small", { class: "muted" }, about));
const input = (id, more = {}) => h("input", { id, class: "input", autocomplete: "off", spellcheck: "false", ...more });

export async function rename() {
  const agent = chosen();
  const text = await askText("Rename this agent", "Name", agent.title, "Rename");
  if (text) act("title", { text });
}

export function limits() {
  const agent = chosen();
  const says = h("p", { class: "bad", role: "status" });
  const limit = input("new-limit", { value: agent.limit, inputmode: "decimal" });
  const minutes = input("new-minutes", { value: agent.minutes, inputmode: "numeric" });
  const { close } = openDialog("Limits", (close) => {
    const save = async (event) => {
      event.preventDefault();
      const numbers = [limit, minutes].map((one) => Number(one.value.replace(",", ".")));
      if (numbers.some((n) => !(n > 0))) return (says.textContent = "Both are numbers above zero.");
      if (await tellForm({ do: "limits", id: agent.id, limit: numbers[0], minutes: Math.round(numbers[1]) }, (words) => (says.textContent = words))) close();
    };
    return h(
      "form",
      { class: "fields", onsubmit: save },
      field("Spending limit in dollars, for everything this agent does", limit, `It has used ${dollars(agent.cost)} so far, by the estimate of Claude's program. Local models cost nothing here.`),
      field("Minutes for one message", minutes),
      says,
      h("footer", {}, h("button", { type: "button", class: "button", onclick: () => close() }, "Cancel"), h("button", { class: "button main" }, "Save")),
    );
  });
}

export async function remove() {
  const agent = chosen();
  const its = agent.branch;
  const left = its && !its.merged && its.files.length > 0;
  const answers = [["Cancel", null], ["Remove", "keep", "danger"]];
  if (its) answers.push(["Remove with its branch", "branch", "danger"]);
  const words = [`${agent.title} stops and leaves the list. Its chats stay under Past chats.`, its && `Its own copy of the project is deleted. The branch ${its.name} is kept unless you remove it too.`, left && "That branch has changes that are not merged."].filter(Boolean).join(" ");
  const answer = await ask("Remove this agent?", words, answers);
  if (answer) tell({ do: "remove", id: agent.id, branch_too: answer === "branch" });
}

/** Asks for the reason of a no. An empty one is fine. */
export function refuse(askId) {
  const agent = state.selected;
  const why = input("why", { maxlength: "500" });
  openDialog("Refuse", (close) => {
    const done = (event) => {
      event.preventDefault();
      tell({ do: "allow", id: agent, ask: askId, how: "no", text: why.value });
      close();
    };
    return h("form", { class: "fields", onsubmit: done }, field("Why not? The agent is told, so it can do something else. You can leave this empty.", why), h("footer", {}, h("button", { type: "button", class: "button", onclick: close }, "Cancel"), h("button", { class: "button main" }, "Refuse")));
  });
}

export function key() {
  const says = h("p", { class: "bad", role: "status" });
  const typed = input("api-key", { type: "password", placeholder: "sk-ant-…" });
  openDialog("Claude API key", (close) => {
    const save = async (value) => (await tellForm({ do: "key", key: value }, (words) => (says.textContent = words))) && close();
    return h(
      "form",
      { class: "fields", onsubmit: (event) => (event.preventDefault(), typed.value.trim() && save(typed.value)) },
      h("p", {}, state.key ? "A key is saved. A new one takes its place." : "Claude's models need an API key from the Claude Console at platform.claude.com. What agents use is charged to it."),
      field("API key", typed, "It is kept in a file on this server that only you can read. It is never shown again, here or in a log."),
      says,
      h("footer", {}, state.key && h("button", { type: "button", class: "button danger", onclick: () => save("") }, "Remove the key"), h("button", { type: "button", class: "button", onclick: close }, "Cancel"), h("button", { class: "button main" }, "Save")),
    );
  });
}

export function models() {
  const list = h("div", { class: "have" });
  const says = h("p", { class: "bad", role: "status" });
  const via = h("select", { id: "via" }, Object.keys(RUNNERS).map((name) => h("option", {}, name)));
  const name = input("name", { maxlength: "100", placeholder: "qwen3:8b" });
  const url = input("url", { inputmode: "url", value: RUNNERS.Ollama });
  const think = h("input", { type: "checkbox", id: "think" });
  via.addEventListener("change", () => {
    if (!url.value.trim() || Object.values(RUNNERS).includes(url.value.trim())) url.value = RUNNERS[via.value];
  });
  const add = async (event) => {
    event.preventDefault();
    says.textContent = "";
    const request = { do: "model-add", name: name.value.trim(), via: via.value, url: url.value.trim(), think: think.checked };
    if (await tellForm(request, (words) => (says.textContent = words))) name.value = "";
  };
  const { dialog } = openDialog("Local models", () => [
    h("p", { class: "muted" }, "Models that run on this server or on your own network. They work with servers that understand Anthropic's messages, such as Ollama, LM Studio and llama.cpp."),
    list,
    h("form", { class: "fields", onsubmit: add }, field("Runs with", via), field("Model name", name, "As that program calls it."), field("Address", url, "localhost is the server that runs this dashboard."), h("label", { class: "check" }, think, "This model can think"), says, h("footer", {}, h("button", { class: "button main" }, "Try and add"))),
  ]);
  keep(dialog, () =>
    patch(
      list,
      state.locals_problem && h("p", { class: "message" }, state.locals_problem),
      state.locals.map((model) => h("div", { class: "row line", "data-key": model.name }, h("div", { class: "wide-text" }, h("b", {}, model.name), h("small", {}, `${model.via}, ${model.url}${model.think ? "" : ", cannot think"}`)), button("Remove", "model-remove", { "data-name": model.name, "aria-label": `Remove ${model.name}` }))),
      Object.entries(state.tries).map(([name, problem]) => h("p", { class: problem ? "message" : "muted", "data-key": `try-${name}` }, problem || `Trying ${name}. It has to read a file, which can take a few minutes the first time.`)),
    ),
  );
}

export function commands() {
  const out = h("div", { class: "answers", role: "log", tabindex: "0", "aria-label": "Commands and answers" });
  const list = h("div", { class: "commands" });
  const typed = h("textarea", { id: "command", class: "input", rows: "1", spellcheck: "false", autocomplete: "off", placeholder: "state" });
  const run = async () => {
    const command = typed.value.trim();
    if (!command) return;
    typed.value = "";
    const answer = await dashboard.ask({ command }).catch((error) => error.answer);
    const shown = JSON.stringify(answer, null, 1);
    out.append(h("pre", { class: "asked" }, command), h("pre", { class: answer.ok ? "" : "bad" }, shown.length > 20_000 ? `${shown.slice(0, 20_000)}\n…` : shown));
    out.scrollTop = out.scrollHeight;
  };
  typed.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || event.shiftKey) return;
    event.preventDefault();
    run();
  });
  openDialog(
    "Commands",
    () => [
      h("p", { class: "muted" }, "Everything on this page can be done with short commands that answer in JSON. They are the same for an agent, but answers, merges and changes to your plan stay with you."),
      h("div", { class: "console" }, list, h("div", {}, out, h("form", { class: "row", onsubmit: (event) => (event.preventDefault(), run()) }, typed, h("button", { class: "button main" }, "Run")))),
    ],
    { wide: true },
  ).dialog.classList.add("tall");
  tell({ command: "help" }).then((answer) => {
    const write = (command) => {
      const needs = command.fields.filter((name) => name.endsWith("*")).map((name) => `${name.slice(0, -1)}=${name === "id*" ? state.selected : ""}`);
      typed.value = [command.name, ...needs].join(" ");
      typed.focus();
    };
    list.append(...(answer?.commands ?? []).map((command) => h("button", { type: "button", class: "quiet", onclick: () => write(command) }, h("code", {}, command.name), h("small", {}, command.about))));
  });
}

export function pastChats() {
  const find = input("find", { type: "search", placeholder: "Search", "aria-label": "Search past chats" });
  const list = h("div", { class: "found" });
  const read = h("div", { class: "reading", tabindex: "0", role: "group", "aria-label": "The chat" });
  const foot = h("footer", {});
  let shown = "";
  let turn = 0;

  const search = async () => {
    const now = ++turn;
    const answer = await tell({ get: "chats", find: find.value.trim() });
    if (!answer || now !== turn) return;
    const chats = answer.chats;
    if (!chats.some((chat) => chat.id === shown)) clear();
    const row = (chat) =>
      h("button", { type: "button", class: "quiet", "data-key": chat.id, "aria-pressed": String(chat.id === shown), onclick: () => look(chat) }, h("b", {}, chat.title), h("small", {}, `${count(chat.count, "message")}, ${ago(Date.now() - chat.changed)}${chat.open ? ", open now" : ""}`), h("small", {}, chat.last));
    list.replaceChildren(...(chats.length ? chats.map(row) : [h("p", { class: "muted" }, find.value.trim() ? "No chat has these words." : "There are no chats yet.")]));
  };
  const clear = () => {
    shown = "";
    dialog.classList.remove("one");
    read.replaceChildren(h("p", { class: "muted" }, "Choose a chat to read it."));
    foot.replaceChildren();
  };
  const look = async (chat) => {
    const answer = await tell({ get: "past-chat", chat: chat.id });
    if (!answer) return;
    shown = chat.id;
    dialog.classList.add("one");
    read.replaceChildren(h("p", { class: "muted" }, [chat.folder, sentWith(chat.with, state.models, state.locals)].join(", ")), ...messages(answer.messages, null));
    read.scrollTop = 0;
    const back = h("button", { type: "button", class: "button back", onclick: clear }, "Back");
    const go = h("button", { type: "button", class: "button main", onclick: () => goOn(chat) }, "Continue this chat");
    const away = h("button", { type: "button", class: "button danger", onclick: () => drop(chat) }, "Delete");
    foot.replaceChildren(...(chat.open ? [back, go] : [back, away, go]));
    search();
  };
  const goOn = async (chat) => {
    const answer = await tell({ do: "chat-open", chat: chat.id });
    if (!answer) return;
    dialog.close();
    select(answer.id, "chat");
  };
  const drop = async (chat) => {
    const yes = await ask("Delete this chat?", `${chat.title} is deleted with everything Claude remembers of it. This cannot be undone.`, [["Cancel", null], ["Delete", true, "danger"]]);
    if (yes && (await tell({ do: "chat-delete", chat: chat.id }))) search();
  };

  const { dialog } = openDialog("Past chats", () => h("div", { class: "past" }, h("div", {}, find, list), h("div", {}, read, foot)), { wide: true });
  dialog.classList.add("tall");
  find.addEventListener("input", search);
  clear();
  search();
}
