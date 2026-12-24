// How the page looks: light or dark on this device, and a theme of colours, font, density and
// corners that belongs to the person. Themes are YAML files, like dashboards.

import { api } from "./api.js";
import { ask, askText, h, icon, toast } from "./dom.js";
import { openPanel } from "./panel.js";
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
/** The first is the usual one. The files of the others are in fonts/, named in style.css. */
const FONTS = ["Hanken Grotesk", "Archivo", "Arimo", "Libre Franklin", "IBM Plex Sans", "B612", "Atkinson Hyperlegible", "IBM Plex Mono", "System"];
/** Accents to choose from: a name, and the colour on a light and on a dark page. The first is the usual one. */
const ACCENTS = [
  ["Orange", "#cf4307", "#ff7038"],
  ["Yellow", "#8a6000", "#f2bd2c"],
  ["Green", "#2b7048", "#63c08a"],
  ["Teal", "#0f6b70", "#55c2c2"],
  ["Blue", "#1f659c", "#62aee6"],
  ["Violet", "#6b4fa0", "#b49ae8"],
  ["Graphite", "#45494b", "#d5d8da"],
];
/** The theme that is made at the first change, for someone who has none. */
const OWN = "My style";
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
  set("--font", theme?.font && (theme.font === "System" ? "system-ui, sans-serif" : `"${theme.font}", system-ui, sans-serif`));
  set("--corners", theme?.corners === undefined ? undefined : `${theme.corners}px`);
  dispatchEvent(new Event("themechange"));
}

/** Shows the page light or dark, and remembers it on this device. */
function useMode(mode) {
  page.dataset.mode = mode;
  localStorage.setItem("mode", mode);
  useTheme(current);
}

export const switchMode = () => useMode(modeOf() === "dark" ? "light" : "dark");

/** Buttons beside each other, of which one is on. `now()` gives the value that is on. */
function segments(label, choices, now, chosen) {
  const buttons = choices.map(([value, words]) => h("button", { class: "button", "data-value": value, onclick: () => chosen(value) }, words));
  const el = h("div", { class: "field" }, h("span", {}, label), h("div", { class: "choice", role: "group", "aria-label": label }, buttons));
  return { el, sync: () => buttons.forEach((button) => button.setAttribute("aria-pressed", String(button.dataset.value === now()))) };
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
 * The panel for the look of the page. `state` holds { themes, theme }, as the server lists them,
 * `user` is whose it is, and `changed(list)` runs with a new list. Changes are saved as you make
 * them, in the theme that is in use. Whoever has none gets one of their own at the first change.
 */
export function openThemes(state, user, changed) {
  let { themes, theme } = state;
  let asYaml = false;
  let timer;
  /** What is being saved. The next change waits for it, because each save needs the last version. */
  let saving = Promise.resolve();
  /** What shows the current choice again after a change: functions. */
  let syncs = [];
  const inside = h("div", { class: "fields" });
  const fail = (error) => toast(`${error.message} ${error.hint ?? ""}`);

  const opened = openPanel("Style", () => inside);
  if (!opened) return;
  opened.panel.addEventListener("close", () => {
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
    const name = await askText("Save as a new style", "Name", "My other style", "Save");
    if (!name) return;
    await settled();
    try {
      const { text } = await api("POST", "yaml", { do: "restyle", theme: { density: "cosy", ...valuesOf(theme), name } });
      const made = await api("POST", "themes", { text });
      await choose(made.id);
    } catch (error) {
      fail(error);
    }
  }

  async function remove() {
    if (!(await ask(`Delete ${theme.name}?`, "The page goes back to the style as designed.", [["Keep", false], ["Delete", true, "danger"]]))) return;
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
    theme = theme ? structuredClone(theme) : { name: OWN, density: "cosy" };
    change(theme);
    useTheme(theme);
    for (const sync of syncs) sync();
    clearTimeout(timer);
    timer = setTimeout(store, WAIT);
  }
  function store(text) {
    clearTimeout(timer);
    timer = undefined;
    const values = valuesOf(theme);
    saving = saving.then(async () => {
      const { id } = theme;
      try {
        if (!id) return await adopt(values);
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

  /** Saves the first changes of someone who used the style as designed, and uses them from now on. */
  async function adopt(values) {
    // An earlier style of one's own stays as it is, and can be chosen again under Saved styles.
    let name = OWN;
    for (let n = 2; themes.some((one) => one.name === name); n++) name = `${OWN} ${n}`;
    theme.name = name;
    const { text } = await api("POST", "yaml", { do: "restyle", theme: { ...values, name } });
    const saved = await api("POST", "themes", { text });
    const list = await api("PUT", "choices", { theme: saved.id });
    themes = list.themes;
    Object.assign(theme, { id: saved.id, text: saved.text, version: saved.version, problem: null });
    changed(null);
    for (const sync of syncs) sync();
  }

  function draw() {
    syncs = [];
    const mode = segments("Brightness", [["light", "Light"], ["dark", "Dark"]], modeOf, (value) => {
      useMode(value);
      changed(null);
      draw();
      inside.querySelector(`[data-value="${value}"]`)?.focus();
    });
    mode.sync();
    inside.replaceChildren(mode.el, ...(asYaml && theme?.id ? yamlPart() : theme?.problem ? yamlPart() : visualPart()), h("p", { class: "muted" }, `Saved for ${user}. Each person keeps their own style. Light or dark is for this device.`), saved());
    for (const sync of syncs) sync();
  }

  /** The styles in files: choosing another one, and seeing one as text. */
  function saved() {
    const list = h("select", { class: "input", id: "theme" });
    list.addEventListener("change", () => choose(list.value));
    const text = h("button", { class: "button", onclick: () => settled().then(() => ((asYaml = !asYaml), draw())) }, icon("code"), asYaml ? "Back to the choices" : "As YAML");
    const gone = h("button", { class: "button danger", onclick: remove }, "Delete it");
    syncs.push(() => {
      list.replaceChildren(h("option", { value: "" }, "As designed"), ...themes.map((t) => h("option", { value: t.id, selected: t.id === theme?.id }, t.name)));
      text.hidden = gone.hidden = !theme?.id;
    });
    return h("details", { open: asYaml }, h("summary", {}, "Saved styles"), h("div", { class: "fields" }, h("label", { for: "theme" }, "Style in use"), list, h("div", { class: "beside" }, h("button", { class: "button", onclick: create }, icon("plus"), "Save as new"), text, gone)));
  }

  function yamlPart() {
    const box = yamlBox("Style as YAML", theme.text, {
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
    const side = modeOf();
    const at = side === "dark" ? 2 : 1;
    const accent = () => theme?.[side]?.accent ?? ACCENTS[0][at];
    const circles = ACCENTS.map((one) => {
      const button = h("button", { "aria-label": one[0], title: one[0], onclick: () => set((t) => chooseAccent(t, one)) });
      button.style.setProperty("--c", one[at]);
      syncs.push(() => button.setAttribute("aria-pressed", String(accent() === one[at])));
      return button;
    });
    const colour = (name) => {
      const [property, words] = COLOURS[name];
      const input = h("input", { type: "color" });
      input.addEventListener("input", () => set((t) => ((t[side] ??= {})[name] = input.value)));
      syncs.push(() => document.activeElement !== input && (input.value = theme?.[side]?.[name] ?? onScreen(property)));
      return h("label", { class: "row" }, h("span", {}, name === "accent" ? "Custom accent" : words), input);
    };
    const back = h("button", { class: "button", onclick: () => choose(null) }, "Back to the style as designed");
    syncs.push(() => (back.hidden = !theme));

    const font = h("select", { class: "input", id: "font" });
    font.append(...["", ...FONTS].map((name) => h("option", { value: name, selected: name === (theme?.font ?? "") }, name || "Style default")));
    font.addEventListener("change", () => set((t) => (font.value ? (t.font = font.value) : delete t.font)));
    const density = segments("Density", Object.entries(DENSITY).map(([value, [words]]) => [value, words]), () => theme?.density ?? "cosy", (value) => set((t) => (t.density = value)));
    syncs.push(density.sync);
    const usual = 4;
    const corners = h("input", { type: "range", id: "corners", min: "0", max: String(Math.max(18, theme?.corners ?? 0)), value: String(theme?.corners ?? usual) });
    corners.addEventListener("input", () => set((t) => (t.corners = Number(corners.value))));
    const radius = h("label", { for: "corners" });
    syncs.push(() => (radius.textContent = `Corner radius, ${theme?.corners ?? usual} px`));

    const main = ["accent", "link", "background", "card", "text"];
    return [
      h("div", { class: "field" }, h("span", {}, "Accent"), h("div", { class: "accents", role: "group", "aria-label": "Accent" }, circles)),
      h("h3", {}, "Colours"),
      ...main.map(colour),
      h("details", {}, h("summary", {}, "More colours"), h("div", { class: "fields" }, Object.keys(COLOURS).filter((name) => !main.includes(name)).map(colour))),
      back,
      h("h3", {}, "Text and space"),
      h("div", { class: "field" }, h("label", { for: "font" }, "Font"), font),
      density.el,
      h("div", { class: "field" }, radius, corners),
    ];
  }

  draw();
}

/** An accent of the list goes with both light and dark. The usual one is no choice at all. */
export function chooseAccent(theme, [, light, dark]) {
  for (const [side, colour] of [["light", light], ["dark", dark]]) {
    if (colour === ACCENTS[0][side === "dark" ? 2 : 1]) {
      delete theme[side]?.accent;
      if (theme[side] && !Object.keys(theme[side]).length) delete theme[side];
    } else (theme[side] ??= {}).accent = colour;
  }
}
