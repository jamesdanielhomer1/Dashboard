// A box for writing YAML that says what is wrong while you type.

import { h } from "./dom.js";

const WAIT = 350;

/**
 * `check(text)` asks the server and gives back what the text means, or fails with a line.
 * `good(result, text)` runs when it is right. Returns { el, set(text), get text(), problem() }.
 */
export function yamlBox(label, text, { check, good }) {
  let timer;
  let turn = 0;
  let wrong = null;
  /** The check that is running, if there is one. */
  let running = null;
  const says = h("p", { class: "says", role: "status" });
  const numbers = h("div", { class: "numbers", "aria-hidden": "true" });
  const area = h("textarea", { class: "input code", "aria-label": label, spellcheck: "false", autocapitalize: "none", wrap: "off", oninput: typed, onscroll: () => (numbers.scrollTop = area.scrollTop) });
  const el = h("div", { class: "yaml" }, h("div", { class: "paper" }, numbers, area), says);

  function count() {
    const lines = area.value.split("\n").length;
    if (numbers.children.length !== lines) numbers.replaceChildren(...Array.from({ length: lines }, (_, i) => h("span", {}, String(i + 1))));
    [...numbers.children].forEach((line, i) => line.classList.toggle("bad", i + 1 === wrong?.line));
    numbers.scrollTop = area.scrollTop;
  }

  function say(error) {
    wrong = error && { line: error.body?.line, text: error.message };
    says.classList.toggle("bad", Boolean(error));
    const line = wrong?.line;
    says.replaceChildren(error ? error.message : "No mistakes", line ? h("button", { class: "button small", type: "button", onclick: () => go(line) }, "Go to the line") : "");
    count();
  }

  function go(line) {
    const lines = area.value.split("\n");
    const from = lines.slice(0, line - 1).join("\n").length + (line > 1 ? 1 : 0);
    area.focus();
    area.setSelectionRange(from, from + (lines[line - 1]?.length ?? 0));
    area.scrollTop = Math.max(0, (line - 4) * parseFloat(getComputedStyle(area).lineHeight));
  }

  function typed() {
    count();
    clearTimeout(timer);
    timer = setTimeout(look, WAIT);
  }

  /** Checks now. Gives true if the text is right. */
  function look() {
    clearTimeout(timer);
    timer = undefined;
    const mine = askServer().finally(() => running === mine && (running = null));
    running = mine;
    return mine;
  }

  async function askServer() {
    const mine = ++turn;
    const asked = area.value;
    try {
      const result = await check(asked);
      if (mine !== turn || !el.isConnected) return false;
      say(null);
      good(result, asked);
      return true;
    } catch (error) {
      if (mine === turn) say(error);
      return false;
    }
  }

  area.value = text;
  count();
  return {
    el,
    say,
    /** Checks what was typed last, if that has not happened yet. False if it is wrong. */
    settle: async () => (timer !== undefined ? look() : (running ?? wrong === null)),
    set(value) {
      if (area.value === value) return;
      clearTimeout(timer);
      timer = undefined;
      running = null;
      turn++;
      area.value = value;
      say(null);
    },
    get text() {
      return area.value;
    },
    /** Text with a mistake in it or not checked yet, or null. */
    get unfinished() {
      return wrong || running || timer !== undefined ? area.value : null;
    },
    look,
    get busy() {
      return document.activeElement === area;
    },
  };
}
