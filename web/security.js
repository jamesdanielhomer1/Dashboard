// The panel for security: who may sign in, for how long, and where you are signed in. The
// changes are fixed commands that the server runs with sudo, like every other action.

import { api } from "./api.js";
import { h, icon, toast } from "./dom.js";
import { duration } from "./format.js";
import { openPanel } from "./panel.js";

/** "Firefox on Linux", worked out from what the browser sends. */
export function browserName(text) {
  const browser = [["Edg", "Edge"], ["OPR", "Opera"], ["Firefox", "Firefox"], ["Chrome", "Chrome"], ["Safari", "Safari"]].find(([mark]) => text.includes(mark));
  const system = [["Android", "Android"], ["iPhone", "iPhone"], ["iPad", "iPad"], ["Windows", "Windows"], ["Mac OS", "Mac"], ["Linux", "Linux"]].find(([mark]) => text.includes(mark));
  return [browser?.[1] ?? "Unknown browser", system && `on ${system[1]}`].filter(Boolean).join(" ");
}

const longTime = (minutes) => (minutes === 60 ? "1 hour" : `${minutes} minutes`);

/** `page.act` runs a change. `signOut(path)` ends this session, or all of them. */
export function openSecurity(page, signOut) {
  const { server } = page;
  const inside = h("div", { class: "fields" });
  const opened = openPanel("Security", () => inside);
  if (!opened) return;
  const fail = (error) => toast(`${error.message} ${error.hint ?? ""}`);

  async function load() {
    try {
      const [account, sessions] = await Promise.all([api("GET", "account"), api("GET", "sessions")]);
      if (account.settings) server.terminal = account.settings.terminal;
      // The one that was used keeps the focus when everything is drawn again.
      const key = inside.contains(document.activeElement) && document.activeElement.dataset.key;
      inside.replaceChildren(...[...rules(account), ...places(sessions), ...connection(account)].filter(Boolean));
      if (key) [...inside.querySelectorAll("[data-key]")].find((el) => el.dataset.key === key)?.focus();
    } catch (error) {
      inside.replaceChildren(h("p", { class: "bad" }, `${error.message} ${error.hint ?? ""}`));
    }
  }

  /** Runs a change and shows what is true afterwards, also when it was not done. */
  const change = (of, op) => page.act(of, op).then(load);

  function onOff(name, on, disabled, chosen) {
    const box = h("input", { type: "checkbox", class: "switch", role: "switch", "aria-label": name, "data-key": name, checked: on, disabled });
    box.addEventListener("change", () => {
      box.checked = on;
      chosen(!on);
    });
    return box;
  }

  function rules({ settings }) {
    if (!settings) return [h("p", { class: "muted" }, "Only administrators see and change here who may sign in. With sudo, the command mainlib set does the same in a terminal.")];
    const people = settings.people.map((one) =>
      h("label", { class: "row" }, h("span", {}, one.name, h("small", {}, one.groups.slice(0, 4).join(", "))), onOff(`${one.name} may sign in`, one.allowed, one.name === server.user, (on) => change(`person:${one.name}`, on ? "person.allow" : "person.refuse"))),
    );
    const timeout = h("select", { class: "input", id: "timeout", "data-key": "timeout" }, settings.choices.map((minutes) => h("option", { value: minutes, selected: minutes === settings.timeout_minutes }, longTime(minutes))));
    timeout.addEventListener("change", () => change(`setting:${timeout.value}`, "setting.timeout"));
    return [
      h("h3", {}, "Allowed users"),
      ...people,
      h("h3", {}, "Access"),
      h("label", { class: "row" }, h("span", {}, "Terminal", h("small", {}, "Turn off to remove shells for everyone")), onOff("Terminal", settings.terminal, false, (on) => change(`setting:${on ? "on" : "off"}`, "setting.terminal"))),
      h("div", { class: "field" }, h("label", { for: "timeout" }, "Sign out after inactivity"), timeout),
    ];
  }

  function places({ sessions, this: mine }) {
    const end = async (id) => {
      try {
        await api("DELETE", `sessions/${id}`);
        toast("That session has ended.");
      } catch (error) {
        fail(error);
      }
      load();
    };
    const row = (one) =>
      h(
        "li",
        {},
        h("div", {}, browserName(one.browser), h("small", {}, `${server.user}, ${one.address}, ${duration(Date.now() - one.started)} ago`)),
        one.id === mine ? h("span", {}, "this one") : h("button", { class: "tool", "aria-label": `Sign out ${browserName(one.browser)}`, title: "Sign out this device", onclick: () => end(one.id) }, icon("close")),
      );
    return [h("h3", {}, "Sessions"), h("ul", { class: "items" }, sessions.map(row)), h("button", { class: "button danger plain", onclick: () => signOut("logout-all") }, "Log out everywhere")];
  }

  function connection({ settings }) {
    const about = settings?.certificate;
    const ends = about && new Date(`${about.ends}T00:00:00`).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
    const rows = [
      ["HTTPS", about ? (about.own ? "on, local certificate" : "on") : "on"],
      ["Certificate ends", ends],
      ["Accepts requests from", [location.origin, ...(settings?.names ?? []).filter((name) => name !== location.hostname)].join(", ")],
      ["Login limit", "5 tries, then a 30 s lock"],
    ];
    const step = (name, words) => h("div", {}, name, h("small", {}, words));
    return [
      h("h3", {}, "Connection"),
      h("dl", {}, rows.filter(([, value]) => value).flatMap(([name, value]) => [h("dt", {}, name), h("dd", {}, value)])),
      h("h3", {}, "How actions reach the server"),
      h("div", { class: "path" }, step("Web service", "user mainlib, no rights"), "→", step("Your process", "fixed actions only"), "→", step(server.system.hostname, `runs as ${server.user}`)),
      h("p", { class: "muted" }, "Your Linux rights are checked before each action, and anything that is not on the list is refused."),
    ];
  }

  load();
}
