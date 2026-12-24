// Small parts that all of the page uses. What a button does is the name in `data-do`, one of
// the ACTIONS in app.js. A field has the name of one of the CHANGES in `data-change`.

import { h, stateMark } from "/dom.js";
import { markOf, wordOf } from "./words.js";

export const button = (words, action, more = {}) => h("button", { type: "button", class: "button", "data-do": action, ...more }, words);

/** Buttons joined into one, of which one is chosen. `list`: [value, words]. */
export const chooser = (action, label, list, chosen) =>
  h("span", { class: "bl-strip", role: "group", "aria-label": label, "data-key": action }, list.map(([value, words]) => button(words, action, { "data-value": value, "aria-pressed": String(value === chosen) })));

/** Tabs. `list`: [value, words, count]. */
export const tabs = (action, label, list, chosen) =>
  h("div", { class: "bl-tabs", role: "tablist", "aria-label": label }, list.map(([value, words, count]) => h("button", { type: "button", role: "tab", "data-do": action, [`data-${action}`]: value, "aria-selected": String(value === chosen) }, words, count ? h("span", { class: "bl-count" }, String(count)) : null)));

export const mark = (job) => h("span", { class: `state ${markOf(job)}` }, stateMark(markOf(job)), wordOf(job));

/** A field with its label above. */
export const field = (label, input, wrong) => h("label", { class: "bl-field" }, h("span", {}, label), input, wrong ? h("small", { class: "bad", role: "alert" }, wrong) : null);

export const select = (list, value, more) => h("select", more, list.map(([is, words]) => h("option", { value: is, selected: is === value }, words)));

export const check = (words, on, more) => h("label", { class: "check" }, h("input", { type: "checkbox", checked: on, ...more }), words);
