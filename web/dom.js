// Builds page elements. Text always goes in as text, never as HTML, so a name that came
// from the server can never become part of the page's code.

const SVG = "http://www.w3.org/2000/svg";

/** h("p", { class: "muted", onclick: f }, "text", otherElement). Leaves out null and false. */
export function h(tag, props = {}, ...children) {
  const el = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (name.startsWith("on")) el.addEventListener(name.slice(2), value);
    else el.setAttribute(name, value === true ? "" : value);
  }
  el.append(...children.flat(Infinity).filter((child) => child !== null && child !== undefined && child !== false));
  return el;
}

const ICONS = {
  user: ["M12 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8z", "M4 21c1-5 4-7 8-7s7 2 8 7"],
  moon: ["M20 14A8 8 0 0 1 10 4a8 8 0 1 0 10 10z"],
  sun: ["M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z", "M12 2v2M12 20v2M2 12h2M20 12h2M5 5l1.500 1.500M17.500 17.500 19 19M5 19l1.500-1.500M17.500 6.500 19 5"],
  plus: ["M12 5v14M5 12h14"],
  gear: ["M4 7h9M17 7h3M4 17h3M11 17h9", "M15 5a2 2 0 1 0 0 4 2 2 0 0 0 0-4z", "M9 15a2 2 0 1 0 0 4 2 2 0 0 0 0-4z"],
  right: ["M4 5h16v14H4zM12 5v14"],
  down: ["M4 5h16v14H4zM4 12h16"],
  large: ["M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"],
  small: ["M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5"],
  pen: ["M4 20l1-4L16 5l3 3L8 19z"],
  undo: ["M9 14 4 9l5-5", "M4 9h10a6 6 0 0 1 0 12h-3"],
  redo: ["M15 14l5-5-5-5", "M20 9H10a6 6 0 0 0 0 12h3"],
  code: ["M8 7l-5 5 5 5M16 7l5 5-5 5"],
  brush: ["M14 4l6 6-8 8H6v-6z", "M4 20h16"],
  more: ["M5 11.500v1M12 11.500v1M19 11.500v1"],
  search: ["M10.500 4a6.500 6.500 0 1 0 0 13 6.500 6.500 0 0 0 0-13z", "M15.500 15.500 21 21"],
  out: ["M8 16 18 6M10 6h8v8"],
  pause: ["M8 5v14M16 5v14"],
  play: ["M7 5l12 7-12 7z"],
  close: ["M6 6l12 12M18 6 6 18"],
  key: ["M8 11a4.500 4.500 0 1 0 0 9 4.500 4.500 0 0 0 0-9z", "M11.500 12.500 20 4M16 8l3 3"],
  terminal: ["M5 7l5 5-5 5M12 18h7"],
  bolt: ["M13 3 5 14h6l-1 7 8-11h-6z"],
};

/** One shape for each state, so that no state is told by its colour alone. */
const STATES = {
  queued: ["M12 5a7 7 0 1 0 0 14 7 7 0 0 0 0-14z"],
  running: ["M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z", "M12 7v5l3.500 2"],
  blocked: ["M12 3 22 20H2z", "M12 10v4M12 17v.1"],
  done: ["M4.500 12.500l5 5L19.500 7"],
  failed: ["M6 6l12 12M18 6 6 18"],
  cancelled: ["M5 12h14"],
};
export const stateMark = (state) => draw(STATES[state]);

export const icon = (name) => draw(ICONS[name]);

function draw(paths) {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", "icon");
  for (const d of paths) {
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", d);
    svg.append(path);
  }
  return svg;
}

/** Changes text only when it differs, so selected text stays selected. */
export function setText(el, text) {
  if (el.textContent !== text) el.textContent = text;
}

/** A short message in the corner that goes away by itself. `words` is text, or a list of parts. */
export function toast(words, time = 6000) {
  const el = h("div", { class: "toast" }, words);
  const box = document.getElementById("toasts");
  box.append(el);
  // A plugin's page may have left this out, and without it the next lines fail.
  box.popover ??= "manual";
  // Shown anew, so that it lies above a window that was opened in the meantime.
  if (box.matches(":popover-open")) box.hidePopover();
  box.showPopover?.();
  setTimeout(() => el.remove(), time);
}

/** A window over the page. `fill(close)` returns what is in it. Returns { dialog, close }. */
export function openDialog(title, fill, { wide = false } = {}) {
  const close = () => dialog.close();
  const dialog = h("dialog", { class: wide ? "large" : "", "aria-label": title, onclose: () => dialog.remove() });
  dialog.append(h("header", {}, h("h2", {}, title), h("button", { class: "button square", "aria-label": "Close", onclick: close }, icon("close"))), ...[fill(close)].flat());
  document.body.append(dialog);
  dialog.showModal();
  return { dialog, close };
}

/** Asks a question. `answers` are [label, value, class]; gives the value, or null for none. */
export function ask(title, text, answers) {
  return new Promise((resolve) => {
    let answer = null;
    const { dialog } = openDialog(title, (close) => [
      h("p", {}, text),
      h("footer", {}, answers.map(([label, value, kind = ""]) => h("button", { class: `button ${kind}`, onclick: () => ((answer = value), close()) }, label))),
    ]);
    dialog.addEventListener("close", () => resolve(answer));
  });
}

/** Asks for one line of text. Gives null if nothing was chosen. */
export function askText(title, label, value, button) {
  return new Promise((resolve) => {
    let answer = null;
    const input = h("input", { class: "input", id: "ask", value, maxlength: "40", required: true, autocomplete: "off" });
    const { dialog } = openDialog(title, (close) => {
      const done = (event) => {
        event.preventDefault();
        answer = input.value.trim() || null;
        close();
      };
      return h("form", { onsubmit: done }, h("label", { for: "ask" }, label), input, h("footer", {}, h("button", { class: "button", type: "button", onclick: close }, "Cancel"), h("button", { class: "button main" }, button)));
    });
    dialog.addEventListener("close", () => resolve(answer));
    input.select();
  });
}
