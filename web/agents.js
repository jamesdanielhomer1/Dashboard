// What agents want and did: requests to allow or decline, notes, changes to take back, and
// the place where commands can be typed by hand.

import { api } from "./api.js";
import { withPassword } from "./doing.js";
import { h, stateMark, toast } from "./dom.js";
import { moment } from "./format.js";
import { openPanel } from "./panel.js";
import { addressOf, launcherOf, pageLink } from "./things.js";

const fail = (error) => toast(`${error.message} ${error.hint ?? ""}`);

/** Changes to the dashboard itself, in the words of a request. */
const WISHES = {
  "plugin.on": (id) => `switch on the plugin ${id}`,
  "plugin.off": (id) => `switch off the plugin ${id}`,
  "plugin.remove": (id) => `remove the plugin ${id}`,
  "person.allow": (name) => `let ${name} sign in here`,
  "person.refuse": (name) => `no longer let ${name} sign in`,
  "setting.terminal": (value) => `switch ${value} terminals for everyone`,
  "setting.timeout": (minutes) => `sign everyone out after ${minutes} minutes without use`,
};

/** "restart films", from "container.restart" and "films". */
export const wish = ({ op, target }) => WISHES[op]?.(target) ?? (target ? `${op.split(".")[1]} ${target}` : `${op.split(".")[1]} the server`);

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

/** What was sent from here lately, newest first: { text, answer }. */
let sent = [];
const MOST_SENT = 12;
/** The next person at this browser starts with an empty list. */
export const forgetCommands = () => (sent = []);

const FOR_AGENT = (address) => `You can work on the server dashboard by sending it text commands. Send each one as POST ${address}/api/commands with the header "Authorization: Bearer YOUR KEY" and the body {"text": "help"}. Every answer is JSON with ok true or false, and errors say what to try.

Start with state and help. Changes to the server wait until a person allows them: send request ID to see the answer. Plugins have commands of their own: plugins lists them.`;

/** The panel with commands. People type here what agents send. */
export function openCommands(known) {
  const desk = known ?? { requests: [], changes: [], notes: [] };
  openPanel("Commands", () => {
    const input = h("textarea", { class: "input code-input", rows: "3", "aria-label": "Command", placeholder: "state", spellcheck: "false", autocapitalize: "off", autofocus: true });
    const recent = h("div", { "aria-live": "polite" });
    const draw = (opened) =>
      recent.replaceChildren(
        ...(sent.length
          ? sent.map(({ text, answer }, i) =>
              h("details", { class: "sent", open: opened && i === 0 }, h("summary", {}, h("span", { class: answer.ok === false ? "bad" : "good" }, stateMark(answer.ok === false ? "failed" : "done")), h("code", {}, text.split("\n")[0])), h("pre", { tabindex: "0", "aria-label": `Answer to ${text}` }, JSON.stringify(answer, null, 1))),
            )
          : [h("p", { class: "muted" }, "None yet.")]),
      );
    const run = async (event) => {
      event?.preventDefault();
      const text = input.value.trim();
      if (!text) return input.focus();
      let answer;
      try {
        answer = await api("POST", "commands", { text });
      } catch (error) {
        answer = error.body ?? { ok: false, error: error.message };
      }
      sent = [{ text, answer }, ...sent].slice(0, MOST_SENT);
      draw(true);
    };
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && !event.shiftKey) run(event);
    });

    const uses = h("div", { class: "uses", hidden: true });
    const all = h("button", { class: "button", type: "button", "aria-expanded": "false", onclick: showAll }, "All commands");
    async function showAll() {
      uses.hidden = !uses.hidden;
      all.textContent = uses.hidden ? "All commands" : "Hide the list";
      all.setAttribute("aria-expanded", String(!uses.hidden));
      if (uses.childElementCount) return;
      try {
        const { commands } = await api("POST", "commands", { text: "help" });
        uses.replaceChildren(
          ...commands.map(({ use, about }) =>
            h("button", { type: "button", onclick: () => ((input.value = use), input.focus(), input.setSelectionRange(use.indexOf(" ") + 1 || use.length, use.length)) }, h("code", {}, use), h("small", { class: "muted" }, about)),
          ),
        );
      } catch (error) {
        fail(error);
      }
    }
    const copy = () => navigator.clipboard.writeText(FOR_AGENT(location.origin)).then(() => toast("Copied."), () => toast("Your browser did not allow copying."));

    const happened = [...desk.requests.map((r) => [r, `${r.agent} asked to ${wish(r)}: ${STAGES[r.state]}.${r.result ? ` ${r.result}` : ""}`]), ...desk.changes.map((c) => [c, `${c.agent} ${c.what}.${c.undone ? " Taken back." : ""}`])].toSorted(([a], [b]) => b.at - a.at).slice(0, 12);
    draw(false);
    return [
      h("h3", {}, "Send a command"),
      h("p", { class: "muted" }, "Agents use this dashboard with short text commands. You can try them here."),
      h("form", { class: "fields", onsubmit: run }, input, h("div", { class: "beside" }, h("button", { class: "button main" }, "Run"), all, h("button", { class: "button", type: "button", onclick: copy }, "Copy for an agent"))),
      uses,
      h("h3", {}, "Recent commands"),
      recent,
      happened.length > 0 && [
        h("h3", {}, "What agents did lately"),
        h("ul", { class: "happened" }, happened.map(([one, words]) => h("li", {}, h("time", { class: "muted" }, moment(one.at)), ` ${words} `, "what" in one && !one.undone && h("button", { class: "button small", onclick: (event) => undo(one.id, event.target) }, "Undo")))),
      ],
      h("details", {}, h("summary", {}, "Give an agent a key"), h("p", {}, "In a terminal on the server:"), h("pre", {}, "sudo mainlib agent add NAME"), h("p", { class: "muted" }, "It shows the key once. A new agent can look, change dashboards, and ask you before anything happens to the server. What it may do is in /etc/mainlib/agents.yaml.")),
    ].flat().filter(Boolean);
  });
}
