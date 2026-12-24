// How the page looks: light or dark on this device, and a theme of colours, font, density and
// corners that belongs to the person. Themes are YAML files, like dashboards.

import { api } from "./api.js";
import { ask, askText, h, icon, openDialog, toast } from "./dom.js";
import { yamlBox } from "./yaml.js";

/** Names in the file, and the CSS colour each one sets. */
const COLOURS = {
  background: ["--bg", "Background"],
  card: ["--card", "Tiles"],
  text: ["--text", "Text"],
  accent: ["--accent", "Accent"],
  link: ["--link", "Links"],
  ok: ["--ok", "Fine"],
  warning: ["--warning", "Warning"],
  critical: ["--critical", "Critical"],
  line1: ["--line1", "First line"],
  line2: ["--line2", "Second line"],
  line3: ["--line3", "Third line"],
};
/** Text size, space inside tiles, space between them, and space above and below the lines of a table. */
const DENSITY = { compact: ["Compact", 13, 13, 3, 4], cosy: ["Cosy", 14, 17, 4, 7], roomy: ["Roomy", 16, 21, 6, 10] };
const FONTS = { "Hanken Grotesk": '"Hanken Grotesk", system-ui, sans-serif', System: "system-ui, sans-serif" };
const WAIT = 500;

const page = document.documentElement;
const modeOf = () => page.dataset.mode;
/** The theme on screen, or null for the usual look. */
let current = null;

export function useSavedMode() {
  page.dataset.mode = localStorage.getItem("mode") === "dark" ? "dark" : "light";
}

/** Black or white, whichever is easier to read on a colour. */
export function textOn(colour) {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const part = parseInt(colour.slice(i, i + 2), 16) / 255;
    return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
  });
  const light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return 1.05 / (light + 0.05) >= (light + 0.05) / 0.05 ? "#ffffff" : "#000000";
}

/** Shows a theme, or the usual look for null. */
export function useTheme(theme) {
  current = theme;
  const own = theme?.[modeOf()] ?? {};
  const set = (name, value) => (value === undefined ? page.style.removeProperty(name) : page.style.setProperty(name, value));
  for (const [name, [property]] of Object.entries(COLOURS)) set(property, own[name]);
  set("--on-accent", own.accent && textOn(own.accent));
  const [, size, pad, gap, row] = DENSITY[theme?.density] ?? [];
  set("--size", size && `${size}px`);
  set("--pad", pad && `${pad}px`);
  set("--gap", gap && `${gap}px`);
  set("--row", row && `${row}px`);
  set("--font", FONTS[theme?.font]);
  set("--corners", theme?.corners === undefined ? undefined : `${theme.corners}px`);
  dispatchEvent(new Event("themechange"));
}

/** Light or dark, for this device. `changed` runs after a switch. */
function modeChoice(changed) {
  const button = (mode, words, picture) => h("button", { class: "button", "aria-pressed": String(modeOf() === mode), onclick: () => use(mode) }, icon(picture), words);
  const box = h("div", { class: "choice", role: "group", "aria-label": "Light or dark" });
  const show = () => box.replaceChildren(button("light", "Light", "sun"), button("dark", "Dark", "moon"));
  function use(mode) {
    page.dataset.mode = mode;
    localStorage.setItem("mode", mode);
    useTheme(current);
    show();
    box.querySelector('[aria-pressed="true"]').focus();
    changed();
  }
  show();
  return box;
}

/** The colour that is on screen now, as the six digits that a colour box needs. */
function onScreen(property) {
  const g = h("canvas", { width: "1", height: "1" }).getContext("2d");
  g.fillStyle = getComputedStyle(page).getPropertyValue(property);
  g.fillRect(0, 0, 1, 1);
  return `#${[...g.getImageData(0, 0, 1, 1).data].slice(0, 3).map((n) => n.toString(16).padStart(2, "0")).join("")}`;
}

/** What a theme says, without what the server adds. */
function valuesOf(theme) {
  const { id: _id, text: _text, version: _version, problem: _problem, ok: _ok, ...values } = theme ?? {};
  return values;
}

/**
 * The window for choosing and changing a theme. `state` holds { themes, theme }, as the server
 * lists them, and `changed(list)` runs with a new list. Changes are saved as you make them.
 */
export function openThemes(state, changed) {
  let { themes, theme } = state;
  let asYaml = false;
  let timer;
  /** What is being saved. The next change waits for it, because each save needs the last version. */
  let saving = Promise.resolve();
  const inside = h("div", { class: "fields" });
  const fail = (error) => toast(`${error.message} ${error.hint ?? ""}`);

  const { dialog } = openDialog("Style", () => inside);
  dialog.addEventListener("close", () => {
    if (timer) store();
    saving.then(() => useTheme(current));
  });

  /** Waits until everything so far is saved. */
  const settled = () => (timer ? store() : saving);

  async function choose(id) {
    await settled();
    await pick(id);
  }
  async function pick(id) {
    try {
      take(await api("PUT", "choices", { theme: id || null }));
    } catch (error) {
      fail(error);
    }
    draw();
  }
  function take(list) {
    ({ themes, theme } = list);
    useTheme(theme);
    changed(list);
  }

  async function create() {
    const name = await askText("New theme", "Name", "My theme", "Create");
    if (!name) return;
    await settled();
    const values = valuesOf(theme);
    try {
      const { text } = await api("POST", "yaml", { do: "restyle", theme: { density: "cosy", ...values, name } });
      const made = await api("POST", "themes", { text });
      await choose(made.id);
    } catch (error) {
      fail(error);
    }
  }

  async function remove() {
    if (!(await ask(`Delete ${theme.name}?`, "The page goes back to the usual look.", [["Keep", false], ["Delete", true, "danger"]]))) return;
    await settled();
    const { id } = theme;
    try {
      await api("PUT", "choices", { theme: null });
      take(await api("DELETE", `themes/${id}`));
      draw();
    } catch (error) {
      fail(error);
    }
  }

  /** Shows a change at once, and saves it after a short pause. */
  function set(change) {
    theme = structuredClone(theme);
    change(theme);
    useTheme(theme);
    clearTimeout(timer);
    timer = setTimeout(store, WAIT);
  }
  function store(text) {
    clearTimeout(timer);
    timer = undefined;
    const { id } = theme;
    const values = valuesOf(theme);
    saving = saving.then(async () => {
      try {
        text ??= (await api("POST", "yaml", { do: "restyle", text: theme.text, theme: values })).text;
        const saved = await api("PUT", `themes/${id}`, { version: theme.version, text });
        // There may be newer changes on screen, so only what belongs to the file is taken over.
        Object.assign(theme, { text: saved.text, version: saved.version, problem: null });
        changed(null);
      } catch (error) {
        fail(error);
        if (error.status === 409) await pick(id);
      }
    });
    return saving;
  }

  function draw() {
    const list = h("select", { class: "input", id: "theme" }, h("option", { value: "" }, "Usual look"), themes.map((t) => h("option", { value: t.id, selected: t.id === theme?.id }, t.name)));
    list.addEventListener("change", () => choose(list.value));
    const top = [modeChoice(() => (changed(null), asYaml || draw())), h("label", { for: "theme" }, "Theme"), h("div", { class: "pair" }, list, h("button", { class: "button", onclick: create }, icon("plus"), "New"))];
    if (!theme) {
      inside.replaceChildren(...top, h("p", { class: "muted" }, "Make a theme to choose your own colours, text size and corners."));
      return;
    }
    const mode = (yes, words) => h("button", { class: "button", "aria-pressed": String(asYaml === yes), onclick: () => ((asYaml = yes), settled().then(draw)) }, words);
    inside.replaceChildren(
      ...top,
      h("div", { class: "choice", role: "group", "aria-label": "How to edit" }, mode(false, "Visual"), mode(true, "YAML")),
      ...(asYaml || theme.problem ? yamlPart() : visualPart()),
      h("footer", {}, h("button", { class: "button danger", onclick: remove }, "Delete theme")),
    );
  }

  function yamlPart() {
    const box = yamlBox("Theme as YAML", theme.text, {
      check: (text) => api("POST", "yaml", { do: "check", kind: "themes", text }),
      good(values, text) {
        if (text === theme.text) return;
        theme = { ...values, id: theme.id, version: theme.version, text: theme.text };
        useTheme(theme);
        store(text);
      },
    });
    const { problem } = theme;
    if (problem) box.say({ message: `Line ${problem.line}: ${problem.text}`, body: problem });
    return [box.el];
  }

  function visualPart() {
    const pick = (id, label, name, choices, usual) => {
      const input = h("select", { class: "input", id }, choices.map(([value, words]) => h("option", { value, selected: value === (theme[name] ?? usual) }, words)));
      input.addEventListener("change", () => set((t) => (t[name] = input.value)));
      return h("div", { class: "field" }, h("label", { for: id }, label), input);
    };
    const corners = h("input", { type: "range", id: "corners", min: "0", max: "24", value: theme.corners ?? 4 });
    corners.addEventListener("input", () => set((t) => (t.corners = Number(corners.value))));
    const side = modeOf();
    const colours = Object.entries(COLOURS).map(([name, [property, words]]) => {
      const input = h("input", { type: "color", value: theme[side]?.[name] ?? onScreen(property) });
      input.addEventListener("input", () => set((t) => ((t[side] ??= {})[name] = input.value)));
      return h("label", { class: "check" }, input, words);
    });
    return [
      pick("density", "Size", "density", Object.entries(DENSITY).map(([value, [words]]) => [value, words]), "cosy"),
      pick("font", "Font", "font", [["Hanken Grotesk", "Hanken Grotesk"], ["System", "This device's own"]], "Hanken Grotesk"),
      h("div", { class: "field" }, h("label", { for: "corners" }, "Round corners"), corners),
      h("fieldset", { class: "field colours" }, h("legend", {}, `Colours when the page is ${side}`), colours),
    ];
  }

  draw();
}
