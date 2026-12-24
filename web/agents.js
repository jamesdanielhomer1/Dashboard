// What agents want and did: requests to allow or decline, notes, changes to take back, and
// the place where commands can be typed by hand.

import { api } from "./api.js";
import { withPassword } from "./doing.js";
import { h, openDialog, toast } from "./dom.js";
import { moment } from "./format.js";
import { addressOf, launcherOf, pageLink } from "./things.js";

const fail = (error) => toast(`${error.message} ${error.hint ?? ""}`);

/** "restart films", from "container.restart" and "films". */
export const wish = ({ op, target }) => (target ? `${op.split(".")[1]} ${target}` : `${op.split(".")[1]} the server`);

const STAGES = { waiting: "waits for you", allowed: "is being done", done: "done", failed: "failed", declined: "declined", cancelled: "taken back" };

/** One request with its two buttons. */
function requestCard(request) {
  const { id, agent, why, warning } = request;
  const decide = async (allow) => {
    for (const button of card.querySelectorAll("button")) button.disabled = true;
    try {
      const answer = await withPassword(`${agent}: ${wish(request)}`, (password) => api("POST", `requests/${id}`, { allow, password }).then((given) => ({ ...given, done: true })));
      if (answer && allow) toast(answer.text ?? "It is being done.");
    } catch (error) {
      fail(error);
    }
    for (const button of card.querySelectorAll("button")) button.disabled = false;
  };
  const card = h(
    "div",
    { class: "request", "data-id": id },
    h("div", {}, h("p", {}, h("b", {}, `The agent ${agent} wants to ${wish(request)}.`), ` It says: “${why}”`), warning && h("p", { class: "muted" }, warning)),
    h("div", { class: "doing" }, h("button", { class: "button", onclick: () => decide(false) }, "Decline"), h("button", { class: "button main", onclick: () => decide(true) }, "Allow")),
  );
  return card;
}

/**
 * Shows what comes in. `box` gets the requests that wait. `go(id)` opens a dashboard.
 * Returns { take(desk) }.
 */
export function createDesk(box, feed, go) {
  let shown = "";
  /** The newest note or change that was there before, or null before the first look. */
  let seen = null;

  const numberOf = (one) => Number(String(one.id).replace(/\D/g, ""));

  function noteOf({ agent, text, open }) {
    const from = agent ? h("b", {}, `${agent}: `) : null;
    const [kind, id] = (open ?? "").split(/:(.*)/s);
    if (kind === "dashboard" && id) return [from, text, h("button", { class: "button small", onclick: () => go(id) }, "Open")];
    const item = open && launcherOf(feed).list.find((one) => one.name === open);
    const address = item && item.pages.map((page) => addressOf(page)).find(Boolean);
    return [from, text, address && pageLink(address, { class: "button small" }, "Open")];
  }

  const changeOf = (change) => [
    h("b", {}, `${change.agent}: `),
    `${change.what}.`,
    h("button", { class: "button small", onclick: (event) => undo(change.id, event.target) }, "Undo"),
  ];

  return {
    take(desk) {
      const waiting = desk.requests.filter((one) => one.state === "waiting");
      const text = JSON.stringify(waiting);
      if (text !== shown) {
        shown = text;
        const old = new Map([...box.children].map((el) => [el.dataset.id, el]));
        box.replaceChildren(...waiting.map((one) => old.get(one.id) ?? requestCard(one)));
      }
      const news = [...desk.notes.map((one) => [one, noteOf]), ...desk.changes.map((one) => [one, changeOf])];
      if (seen !== null) for (const [one, words] of news) if (numberOf(one) > seen && !one.undone) toast(words(one), 15_000);
      // The numbers begin again when the server program does.
      seen = Math.max(0, ...news.map(([one]) => numberOf(one)));
    },
  };
}

async function undo(id, button) {
  button.disabled = true;
  try {
    await api("POST", `changes/${id}/undo`);
    button.replaceWith(" Taken back.");
  } catch (error) {
    fail(error);
    button.disabled = false;
  }
}

/** The panel with commands. People type here what agents send. */
export function openCommands(known) {
  const desk = known ?? { requests: [], changes: [], notes: [] };
  openDialog(
    "Commands",
    () => {
      const input = h("textarea", { class: "input code-input", rows: "2", "aria-label": "Command", placeholder: "help", spellcheck: "false", autocapitalize: "off", autofocus: true });
      const answer = h("pre", { class: "answer", tabindex: "0", "aria-label": "Answer", "aria-live": "polite" });
      const run = async (event) => {
        event?.preventDefault();
        answer.textContent = "…";
        try {
          answer.textContent = JSON.stringify(await api("POST", "commands", { text: input.value.trim() || "help" }), null, 2);
        } catch (error) {
          answer.textContent = JSON.stringify(error.body ?? { error: error.message }, null, 2);
        }
      };
      input.addEventListener("keydown", (event) => {
        if (event.key === "Enter" && !event.shiftKey) run(event);
      });
      const list = h("div", { class: "uses" });
      api("POST", "commands", { text: "help" })
        .then(({ commands }) =>
          list.replaceChildren(
            ...commands.map(({ use, about }) =>
              h("button", { onclick: () => ((input.value = use), input.focus(), input.setSelectionRange(use.indexOf(" ") + 1 || use.length, use.length)) }, h("code", {}, use), h("span", { class: "muted" }, about)),
            ),
          ),
        )
        .catch(fail);
      const happened = [...desk.requests.map((r) => [r, `${r.agent} asked to ${wish(r)}: ${STAGES[r.state]}.${r.result ? ` ${r.result}` : ""}`]), ...desk.changes.map((c) => [c, `${c.agent} ${c.what}.${c.undone ? " Taken back." : ""}`])].toSorted(([a], [b]) => b.at - a.at).slice(0, 12);
      return [
        h("p", { class: "muted" }, "Everything here can also be done by an agent with a key. An agent asks you before it does something to the server."),
        h("form", { class: "ask-line", onsubmit: run }, input, h("button", { class: "button main" }, "Send")),
        answer,
        h("details", {}, h("summary", {}, "All commands"), list),
        h("details", {}, h("summary", {}, "What agents did lately"), happened.length ? h("ul", { class: "happened" }, happened.map(([one, words]) => h("li", {}, h("time", { class: "muted" }, moment(one.at)), ` ${words} `, "what" in one && !one.undone && h("button", { class: "button small", onclick: (event) => undo(one.id, event.target) }, "Undo")))) : h("p", { class: "muted" }, "Nothing yet.")),
        h(
          "details",
          {},
          h("summary", {}, "Give an agent a key"),
          h("p", {}, "In a terminal on the server:"),
          h("pre", {}, "sudo mainlib agent add NAME"),
          h("p", { class: "muted" }, "It shows the key once. A new agent can look, change dashboards, and ask you before anything happens to the server. What it may do is in /etc/mainlib/agents.yaml."),
        ),
      ];
    },
    { wide: true },
  );
}
