// What needs attention now: the bell in the top bar with its panel, and the list that the panel
// and the tile share. The server works out the alerts, see crates/mainlib/src/web/alerts.rs.

import { api } from "./api.js";
import { h, icon, toast } from "./dom.js";
import { duration } from "./format.js";
import { openPanel } from "./panel.js";

const TITLE = "Alerts";
const fail = (error) => toast(`${error.message} ${error.hint ?? ""}`);

/** The alerts that nobody has said they saw. */
export const unseen = (feed) => (feed.alerts?.alerts ?? []).filter((alert) => !alert.acknowledged);

/** A list of the alerts, and update() for when they may have changed. */
export function alertList(page) {
  const { feed } = page;
  const list = h("ul", { class: "items alerts" });
  const none = h("p", { class: "muted" }, "Nothing needs attention.");
  let shown = "";

  const row = ({ key, text, level, since, acknowledged, thing }, now) =>
    h(
      "li",
      { "data-key": key, class: acknowledged ? "seen" : "" },
      h("i", { class: "dot", "data-level": level, role: "img", "aria-label": level }),
      h("div", {}, text, h("small", {}, `${acknowledged ? "Acknowledged, " : ""}for ${duration(Math.max(0, now - since))}`)),
      thing && h("button", { class: "tool", "aria-label": `Show it: ${text}`, title: "Show it", onclick: () => page.show(thing) }, icon("out")),
      !acknowledged && h("button", { class: "tool", "aria-label": `Acknowledge: ${text}`, title: "Acknowledge", onclick: () => api("POST", "alerts/acknowledge", { key }).catch(fail) }, icon("check")),
    );

  return {
    el: h("div", {}, list, none),
    update() {
      const alerts = feed.alerts?.alerts;
      const now = feed.serverNow(performance.now()) ?? Date.now();
      const rows = (alerts ?? []).map((alert) => row(alert, now));
      const text = rows.map((el) => el.outerHTML).join("");
      none.hidden = !alerts || alerts.length > 0;
      if (text === shown) return;
      shown = text;
      const active = list.contains(document.activeElement) ? document.activeElement : null;
      const [key, title] = [active?.closest("li").dataset.key, active?.title];
      list.replaceChildren(...rows);
      if (key) [...list.children].find((el) => el.dataset.key === key)?.querySelector(`button[title="${title}"], button`)?.focus();
    },
  };
}

/** One switch for each rule, and the limit of those that have one. */
function ruleList(feed) {
  const el = h("div", { class: "fields rules" });
  let shown = "";
  const save = (id, change) => api("PUT", "alerts/rules", { id, ...change }).catch((error) => {
    fail(error);
    shown = "";
  });

  function row({ id, name, unit, on, above }) {
    const limit = above !== null && h("input", { type: "number", class: "input", min: "1", max: "150", value: above, "aria-label": `${name}, limit in ${unit}`, "data-rule": `${id} limit` });
    if (limit) limit.addEventListener("change", () => save(id, { above: limit.valueAsNumber || above }));
    const toggle = h("input", { type: "checkbox", class: "switch", role: "switch", checked: on, "aria-label": name, "data-rule": id });
    toggle.addEventListener("change", () => save(id, { on: toggle.checked }));
    return h("label", { class: "row" }, h("span", {}, above === null ? name : `${name} ${above}${unit}`), limit, toggle);
  }

  return {
    el,
    update() {
      const text = JSON.stringify(feed.alerts?.rules ?? []);
      if (text === shown) return;
      shown = text;
      const focused = el.contains(document.activeElement) && document.activeElement.dataset.rule;
      el.replaceChildren(...(feed.alerts?.rules ?? []).map(row));
      if (focused) [...el.querySelectorAll("[data-rule]")].find((one) => one.dataset.rule === focused)?.focus();
    },
  };
}

/** Everything about alerts that the page itself shows: { button, open(), update() }. */
export function createAlerts(page) {
  const { feed } = page;
  const count = h("b", { hidden: true });
  const bell = h("button", { class: "button square", onclick: () => open() }, icon("bell"));
  /** The parts of the panel while it is open. */
  let parts = [];
  /** The names of the alerts that were there before. Null before the first list. */
  let known = null;

  function open() {
    const opened = openPanel(TITLE, () => {
      parts = [alertList(page), ruleList(feed)];
      for (const part of parts) part.update();
      return [parts[0].el, h("h3", {}, "Rules"), parts[1].el];
    });
    opened?.panel.addEventListener("close", () => (parts = []));
  }

  function update() {
    const waiting = unseen(feed);
    const words = waiting.length === 0 ? TITLE : waiting.length === 1 ? "1 alert" : `${waiting.length} alerts`;
    count.hidden = waiting.length === 0;
    if (count.textContent !== String(waiting.length)) count.textContent = waiting.length;
    if (bell.title !== `${words} (A)`) {
      bell.title = `${words} (A)`;
      bell.setAttribute("aria-label", words);
    }
    for (const part of parts) part.update();
    if (!feed.alerts) return;
    const all = feed.alerts.alerts;
    if (known) for (const { key, text, level, acknowledged } of all) if (!known.has(key) && !acknowledged) toast([h("i", { class: "dot", "data-level": level }), " ", text]);
    known = new Set(all.map(({ key }) => key));
  }

  update();
  return { button: h("span", { class: "counted" }, bell, count), open, update };
}
