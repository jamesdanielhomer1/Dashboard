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
  cpu: ["M6 6h12v12H6z", "M9 9h6v6H9z", "M9 2v4M15 2v4M9 18v4M15 18v4M2 9h4M2 15h4M18 9h4M18 15h4"],
  ram: ["M2 7h20v9H2z", "M6 16v3M10 16v3M14 16v3M18 16v3M6 10v3M10 10v3M14 10v3M18 10v3"],
  disk: ["M5 5h14l3 8v6H2v-6z", "M2 13h20M6 16h.01M10 16h.01"],
  temp: ["M14 14.8V4a2 2 0 0 0-4 0v10.8a4 4 0 1 0 4 0z"],
  net: ["M7 17V4M3 8l4-4 4 4M17 7v13M13 16l4 4 4-4"],
  clock: ["M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z", "M12 7v5l3 2"],
  chart: ["M3 3v18h18", "m7 15 4-5 3 3 5-7"],
  gauge: ["M4 18a9 9 0 1 1 16 0", "m12 14 4-5"],
  box: ["m12 3 8 4.5v9L12 21l-8-4.5v-9z", "m4 7.5 8 4.5 8-4.5M12 12v9"],
  gear: ["M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z", "M12 2v4M12 18v4M4.9 4.9l2.8 2.8M16.3 16.3l2.8 2.8M2 12h4M18 12h4M4.9 19.1l2.8-2.8M16.3 7.7l2.8-2.8"],
  vm: ["M3 4h18v12H3z", "M8 20h8M12 16v4"],
  share: ["M3 6h6l2 2h10v11H3z"],
  gpu: ["M2 6h18v11H2z", "M11 8.5a3 3 0 1 0 0 6 3 3 0 0 0 0-6z", "M20 9h2M20 13h2M5 17v3M9 17v3"],
  ups: ["M3 7h16v10H3z", "M22 10v4M11 9l-2 3h4l-2 3"],
  proc: ["M4 6h16M4 12h10M4 18h13"],
  up: ["M12 20V6M6 12l6-6 6 6"],
  shield: ["M12 3 5 6v5c0 5 3 8 7 10 4-2 7-5 7-10V6z"],
  terminal: ["m5 7 5 5-5 5M12 18h7"],
  log: ["M6 3h9l4 4v14H6zM9 10h7M9 14h7M9 18h4"],
  bolt: ["M13 2 5 13h6l-1 9 8-12h-6z"],
  grid: ["M4 4h6v6H4z", "M14 4h6v6H14z", "M4 14h6v6H4z", "M14 14h6v6H14z"],
  heat: ["M4 4h4v4H4zM10 4h4v4h-4zM16 4h4v4h-4zM4 10h4v4H4zM10 10h4v4h-4zM16 10h4v4h-4zM4 16h4v4H4zM10 16h4v4h-4z"],
  line: ["M3 7h7M13 7h8M3 12h12M18 12h3M3 17h4M10 17h11"],
  code: ["m8 7-5 5 5 5M16 7l5 5-5 5"],
  bell: ["M6 16V10a6 6 0 0 1 12 0v6l2 2H4zM10 21h4"],
  list: ["M9 6h11M9 12h11M9 18h11M4 6h.01M4 12h.01M4 18h.01"],
  play: ["M7 4v16l12-8z"],
  stop: ["M6 6h12v12H6z"],
  pause: ["M8 5v14M16 5v14"],
  restart: ["M20 11a8 8 0 1 0-2 6M20 4v7h-7"],
  undo: ["M9 7 4 12l5 5M4 12h11a5 5 0 0 1 0 10h-2"],
  redo: ["m15 7 5 5-5 5M20 12H9a5 5 0 0 0 0 10h2"],
  more: ["M5 12h.01M12 12h.01M19 12h.01"],
  close: ["M6 6l12 12M18 6 6 18"],
  plus: ["M12 5v14M5 12h14"],
  large: ["M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"],
  small: ["M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5"],
  link: ["M10 14a4 4 0 0 0 6 0l3-3a4 4 0 0 0-6-6l-1 1M14 10a4 4 0 0 0-6 0l-3 3a4 4 0 0 0 6 6l1-1"],
  pen: ["m4 20 1-5L16 4l4 4L9 19z"],
  right: ["M3 4h18v16H3z", "M12 4v16"],
  down: ["M3 4h18v16H3z", "M3 12h18"],
  search: ["M11 5a6 6 0 1 0 0 12 6 6 0 0 0 0-12z", "m20 20-4.500-4.500"],
  user: ["M12 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8z", "M4 21c1-5 4-7 8-7s7 2 8 7"],
  power: ["M12 3v9M7 6a8 8 0 1 0 10 0"],
  brush: ["M20 4 10 14M8 14c-3 0-4 2-4 6 4 0 6-1 6-4z"],
  out: ["M14 4h6v6M20 4 11 13M18 14v6H4V6h6"],
  file: ["M6 3h9l4 4v14H6zM14 3v5h5"],
  screen: ["M2 4h20v13H2z", "M7 21h10"],
  keys: ["M2 6h20v12H2z", "M6 10h.01M10 10h.01M14 10h.01M18 10h.01M7 14h10"],
  moon: ["M20 14A8 8 0 0 1 10 4a8 8 0 1 0 10 10z"],
  home: ["M3 11 12 4l9 7M6 9v11h12V9"],
  check: ["m5 13 4 4L19 7"],
  info: ["M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z", "M12 11v5M12 8h.01"],
  plug: ["M9 3v5M15 3v5M6 8h12v4a6 6 0 0 1-12 0zM12 18v4"],
  flow: ["M3 4h7v5H3z", "M14 15h7v5H14z", "M6.500 9v5a3.500 3.500 0 0 0 3.500 3.500h4"],
  cube: ["m12 3 8 4.500v9L12 21l-8-4.500v-9z", "m4 7.500 8 4.500 8-4.500M12 12v9"],
  orb: ["M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16z", "M8 10a5 5 0 0 1 4-3"],
  sun: ["M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z", "M12 2v2M12 20v2M2 12h2M20 12h2M5 5l1.500 1.500M17.500 17.500 19 19M5 19l1.500-1.500M17.500 6.500 19 5"],
  key: ["M8 11a4.500 4.500 0 1 0 0 9 4.500 4.500 0 0 0 0-9z", "M11.500 12.500 20 4M16 8l3 3"],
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

/** A picture by its name. A name that is not known gives the plug. */
export function icon(name) {
  const picture = draw(Object.hasOwn(ICONS, name) ? ICONS[name] : ICONS.plug);
  if (name === "more") picture.classList.add("dots");
  return picture;
}

/** The same as h(), for the parts of a drawing. */
export function shape(tag, props = {}, ...children) {
  const el = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(props)) el.setAttribute(name, value);
  el.append(...children.flat());
  return el;
}

function draw(paths) {
  const lines = paths.map((d) => shape("path", { d }));
  return shape("svg", { viewBox: "0 0 24 24", "aria-hidden": "true", class: "icon" }, lines);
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
