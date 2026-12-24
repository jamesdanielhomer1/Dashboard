// The form for a new agent: where it works and how much it may spend. What it should do is
// typed in the box below, and the model is chosen there too.

import { h } from "/dom.js";
import { dashboard } from "/kit.js";
import { button } from "./side.js";
import { draw, state, tell } from "./store.js";
import { isLocal, localId } from "./words.js";

/** After the last key, before the folder is looked at. */
const PAUSE = 300;

let timer;
let asked = 0;

export function fresh() {
  const form = state.fresh;
  form.with ??= usual();
  const about = form.about;
  return [
    h("h2", { "data-key": "title" }, "New agent"),
    missing(),
    h(
      "div",
      { class: "fields", "data-key": "fields" },
      h(
        "div",
        { class: "field" },
        h("label", { for: "folder" }, "Project folder on this server"),
        h("input", { id: "folder", class: "input", list: "folders", autocomplete: "off", spellcheck: "false", placeholder: "~/my-project" }),
        h("datalist", { id: "folders" }),
        h("p", { class: form.problem ? "bad" : "muted", role: "status" }, form.problem || (about ? describe(about) : "The agent reads and changes files in this folder, as you.")),
      ),
      about?.branch && h("label", { class: "check", "data-key": "copy" }, h("input", { type: "checkbox", id: "own-copy" }), "Work in its own copy, on its own branch"),
      about?.rules.length > 0 && rules(about),
      h(
        "div",
        { class: "row limits", "data-key": "limits" },
        !isLocal(form.with?.model ?? "") && h("div", { class: "field" }, h("label", { for: "limit" }, "Spending limit in dollars"), h("input", { id: "limit", class: "input", inputmode: "decimal", autocomplete: "off", placeholder: String(state.limit) })),
        h("div", { class: "field" }, h("label", { for: "minutes" }, "Minutes for one message"), h("input", { id: "minutes", class: "input", inputmode: "numeric", autocomplete: "off", placeholder: String(state.minutes) })),
      ),
      h("p", { class: "muted", "data-key": "asks" }, "It may read and change files in its folder and make a plan. It asks you before it runs programs or reaches the internet."),
    ),
  ];
}

/** What has to be there before any agent can run. */
function missing() {
  if (!state.claude) return h("p", { class: "message", "data-key": "missing" }, `Claude's program is not installed for you on this server. ${state.install} tells how. Start this plugin again after that.`);
  if (state.key || state.locals.length) return null;
  return h("div", { class: "message", "data-key": "missing" }, h("p", {}, "An agent needs a model. Add an Anthropic API key for Claude, or a model that runs on your own network."), h("div", { class: "row" }, button("Add an API key", "key"), button("Add a local model", "models")));
}

function describe({ folder, branch }) {
  return branch ? `${folder} is a Git project, now on ${branch}.` : `${folder} is not a Git project. The agent changes the files in it directly, and there is no branch to merge.`;
}

function rules({ folder, rules, trusted }) {
  return h(
    "div",
    { class: "rules", "data-key": "rules" },
    h("p", {}, trusted ? "You trust this folder. The agent uses what it brings:" : "This folder brings things of its own. They stay off until you trust the folder, because they can run programs as you:"),
    h("ul", {}, rules.map((rule) => h("li", {}, rule))),
    button(trusted ? "Stop trusting it" : "Trust this folder", "trust", { "data-folder": folder, "data-on": trusted ? "" : "1" }),
  );
}

function usual() {
  if (state.key || !state.locals.length) return { model: state.models[0].id, effort: state.models[0].usual, thinking: true };
  return { model: localId(state.locals[0].name), effort: "medium", thinking: true };
}

/** Typing in the form. Called for every input in it. */
export function typed(input) {
  const form = state.fresh;
  if (input.id === "own-copy") form.own_copy = input.checked;
  else if (input.id === "limit" || input.id === "minutes") form[input.id] = input.value;
  else if (input.id === "folder") {
    Object.assign(form, { folder: input.value, about: null, problem: "" });
    clearTimeout(timer);
    timer = setTimeout(look, PAUSE);
  } else return;
  draw();
}

/** Looks at the folder that is typed, and offers others. */
export async function look() {
  const form = state.fresh;
  const turn = ++asked;
  const folder = form.folder.trim();
  const get = (request) => dashboard.ask(request).catch((error) => ({ problem: error.message }));
  const [about, offers] = await Promise.all([folder ? get({ get: "folder", folder }) : null, get({ get: "folders", folder })]);
  if (turn !== asked) return;
  form.about = about?.problem ? null : about;
  form.problem = about?.problem ?? "";
  draw();
  document.getElementById("folders")?.replaceChildren(...(offers.folders ?? []).map((value) => h("option", { value })));
}

/** After drawing: what a person set themselves is not an attribute, so it goes in here. */
export function fill() {
  const copy = document.getElementById("own-copy");
  if (copy) copy.checked = state.fresh.own_copy;
  for (const id of ["folder", "limit", "minutes"]) {
    const input = document.getElementById(id);
    if (input && input !== document.activeElement && input.value !== state.fresh[id]) input.value = state.fresh[id];
  }
}

/** Starts the agent. Tells if that worked. */
export async function begin(text) {
  const form = state.fresh;
  const number = (typed) => (typed.trim() ? Number(typed.trim().replace(",", ".")) : undefined);
  const [limit, minutes] = [number(form.limit), number(form.minutes)];
  if (Number.isNaN(limit) || Number.isNaN(minutes)) {
    form.problem = "The limits are numbers.";
    draw();
    return false;
  }
  const answer = await tell({ do: "start", text, folder: form.folder.trim(), own_copy: Boolean(form.about?.branch) && form.own_copy, limit, minutes, ...form.with });
  if (!answer) return false;
  Object.assign(form, { limit: "", minutes: "" });
  return answer.id;
}
