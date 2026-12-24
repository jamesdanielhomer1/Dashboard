// Edit mode: the bar above the tiles, undo and redo, and the panel beside them with the tile
// settings, the list of tiles, or the whole dashboard as YAML. Nothing is saved before Save.

import { api } from "./api.js";
import { ask, h, icon, toast } from "./dom.js";
import { noRoom } from "./grid.js";
import * as L from "./layout.js";
import { pluginTiles } from "./plugins.js";
import { closePanel } from "./panel.js";
import { METRICS } from "./settings.js";
import { listOf, timersOf } from "./things.js";
import { titleOf } from "./tiles/frame.js";
import { openComposer } from "./composer.js";
import { logChoice } from "./tiles/logs/tile.js";
import { approve } from "./tiles/script/tile.js";
import { yamlBox } from "./yaml.js";

const UNDO_STEPS = 60;
/** What was not saved when a session ended, by person and dashboard, for as long as the page is open. */
const drafts = new Map();

let known;
/** The tile types and settings the server accepts, and the tiles of plugins. */
async function schema() {
  known ??= api("GET", "schema").catch((error) => ((known = undefined), Promise.reject(error)));
  const own = await known;
  return { ...own, tiles: [...own.tiles, ...pluginTiles()] };
}

/**
 * Starts edit mode for a dashboard. `ctx` holds { grid, bar, aside, user, done(saved) }.
 * Returns { stop(), leave() }, where leave() asks about unsaved changes and says if it is fine to go.
 */
export function startEditor(dashboard, ctx) {
  const { grid, bar, aside } = ctx;
  const draftKey = `${ctx.user}/${dashboard.id}/${dashboard.version}`;
  const start = { text: dashboard.text, name: dashboard.name, layout: structuredClone(dashboard.layout) };
  let now = drafts.get(draftKey) ?? start;
  let version = dashboard.version;
  let undo = [];
  let redo = [];
  let lastKey = null;
  /** { kind, id, el, refresh() } */
  let panel = null;
  let saving = false;
  let elsewhere = false;
  /** YAML with a mistake, kept while its panel is closed. */
  let unfinished = null;
  let stopped = false;

  if (drafts.delete(draftKey)) toast("Your changes from before are back. They are not saved yet.");

  const changed = () => now.text !== start.text || now.name !== start.name || !L.same(now.layout, start.layout);
  const arrange = () => api("POST", "yaml", { do: "arrange", text: now.text, name: now.name, layout: L.toSend(now.layout) });

  /* ----- changing ----- */

  /** Every change goes through here, so that it can be undone. Changes in a row with one `key` are one step. */
  function apply(next, key = null) {
    if (!key || key !== lastKey) {
      undo.push(now);
      if (undo.length > UNDO_STEPS) undo.shift();
    }
    lastKey = key;
    if (unfinished !== null && key !== "yaml") toast("The YAML with the mistake is dropped, because you changed the tiles.");
    unfinished = null;
    redo = [];
    now = next;
    show();
  }

  function change(f, key) {
    const layout = L.tidy(f(structuredClone(now.layout)));
    if (!grid.fits(layout)) {
      // Taking something away or moving an edge is fine even where the window is too small.
      if (L.walk(layout).length > L.walk(now.layout).length || grid.fits(now.layout)) {
        noRoom();
        return false;
      }
    }
    if (!L.same(layout, now.layout)) apply({ ...now, layout }, key);
    return true;
  }

  function step(from, to) {
    if (!from.length) return;
    to.push(now);
    now = from.pop();
    lastKey = null;
    unfinished = null;
    show();
    // The tile that had the focus may be gone.
    if (document.activeElement === document.body) grid.focus(L.places(now.layout)[0]?.id);
  }

  function show() {
    grid.show(now.layout);
    drawBar();
    if (panel?.id && !L.find(now.layout, panel.id)) close();
    panel?.refresh();
  }

  const offer = {
    change,
    settings: (id) => settings(id),
    add: (id, where) => gallery(id, where),
    remove(id) {
      const name = titleOf(L.find(now.layout, id));
      const place = L.placeOf(now.layout, id);
      const next = L.places(now.layout).find((p) => p !== place);
      if (!change((layout) => L.remove(layout, id))) return;
      toast(`${name} is removed. Undo brings it back.`);
      grid.focus(L.placeOf(now.layout, place.id)?.id ?? L.placeOf(now.layout, L.tilesOf(place).find((t) => t.id !== id)?.id)?.id ?? next?.id);
    },
    split(id, side) {
      const twin = L.copy(L.find(now.layout, id));
      const place = L.placeOf(now.layout, id).id;
      if (change((layout) => L.add(layout, twin, place, side))) settings(twin.id);
    },
  };

  /* ----- the bar ----- */

  const button = (picture, words, action, props = {}) => h("button", { class: "button", onclick: action, ...props }, picture && icon(picture), words);

  function drawBar() {
    const focus = bar.contains(document.activeElement) ? document.activeElement.dataset.key : null;
    bar.replaceChildren(
      h("p", {}, elsewhere ? h("b", {}, "This dashboard was changed somewhere else in the meantime. Saving asks you what to do.") : "Drag a tab to move it. Drag a title to move a tile: to the middle to swap, to an edge to split, to a title to add a tab. Drag the gaps to resize."),
      button("plus", "Add tile", () => gallery(null), { "data-key": "add" }),
      button("undo", "Undo", () => step(undo, redo), { "data-key": "undo", disabled: !undo.length }),
      button("redo", "Redo", () => step(redo, undo), { "data-key": "redo", disabled: !redo.length }),
      button("code", "YAML", () => (panel?.kind === "yaml" ? close() : yaml()), { "data-key": "yaml", "aria-pressed": String(panel?.kind === "yaml") }),
      button(null, "Discard", discard, { "data-key": "discard" }),
      button(null, saving ? "Saving" : "Save", save, { "data-key": "save", class: "button main", disabled: saving }),
    );
    if (focus) (bar.querySelector(`[data-key="${focus}"]:not(:disabled)`) ?? bar.querySelector('[data-key="save"]')).focus();
  }

  async function discard() {
    if (changed() && !(await ask("Throw away your changes?", "The dashboard goes back to the last saved version.", [["Keep editing", false], ["Throw away", true, "danger"]]))) return;
    ctx.done(null);
  }

  /** Saves, and ends edit mode. Gives false if that did not work. */
  async function save() {
    if (saving) return false;
    if (unfinished !== null || (panel?.settle && !(await panel.settle()))) {
      if (unfinished !== null) yaml();
      toast("The YAML has a mistake. Correct it first.");
      return false;
    }
    if (!changed()) {
      ctx.done(null);
      return true;
    }
    saving = true;
    drawBar();
    try {
      const { text } = await arrange();
      ctx.done(await put(text));
      return true;
    } catch (error) {
      if (error) toast(`${error.message} ${error.hint ?? ""}`);
      return false;
    } finally {
      saving = false;
      if (bar.isConnected && !stopped) drawBar();
    }
  }

  async function put(text) {
    try {
      return await api("PUT", `dashboards/${dashboard.id}`, { version, text });
    } catch (error) {
      if (error.status === 404) {
        const again = await ask("This dashboard is gone", "It was deleted or renamed somewhere else. You can save yours as a new one.", [["Keep editing", false], ["Save as new", true, "main"]]);
        if (!again) throw null;
        return api("POST", "dashboards", { text });
      }
      if (error.status !== 409) throw error;
      const answer = await ask("This dashboard was changed somewhere else", "If you save your version, it takes the place of the other one.", [["Keep editing", null], ["Use the other version", "theirs"], ["Save mine", "mine", "main"]]);
      if (!answer) throw null;
      const theirs = await api("GET", `dashboards/${dashboard.id}`);
      if (answer === "theirs") return theirs;
      version = theirs.version;
      return put(text);
    }
  }

  /* ----- the panel ----- */

  /** `fill(inside, panel)` puts things in, and may set refresh(), settle() and closed() on the panel. */
  function open(kind, title, id, fill) {
    closePanel();
    const inside = h("div", { class: "inside" });
    const before = panel;
    before?.closed?.();
    panel = { kind, id, refresh() {} };
    fill(inside, panel);
    aside.replaceChildren(h("header", {}, h("h2", {}, title), h("button", { class: "button square", "aria-label": "Close", onclick: () => close(true) }, icon("close"))), inside);
    aside.hidden = false;
    aside.setAttribute("aria-label", title);
    if (before?.kind !== kind || before.id !== id) inside.querySelector("input, select, textarea, button")?.focus({ preventScroll: true });
    drawBar();
  }

  function close(back = false) {
    const id = panel?.id;
    panel?.closed?.();
    panel = null;
    aside.hidden = true;
    aside.replaceChildren();
    drawBar();
    if (back) id && L.find(now.layout, id) ? grid.focus(id) : bar.querySelector("button")?.focus();
  }

  function yaml(problem = null) {
    open("yaml", "Dashboard as YAML", null, (inside, me) => {
      const box = yamlBox("Dashboard as YAML", unfinished ?? now.text, {
        check: (text) => api("POST", "yaml", { do: "check", kind: "dashboards", text }),
        good({ name, layout }, text) {
          if (text === now.text) return;
          apply({ text, name, layout: L.withIds(layout, now.layout) }, "yaml");
        },
      });
      let turn = 0;
      /** Shows what would be saved now, unless someone is typing. */
      async function refresh() {
        const mine = ++turn;
        if (box.busy) return;
        try {
          const { text } = await arrange();
          if (mine === turn && !box.busy) box.set(text);
        } catch (error) {
          if (mine === turn) box.say(error);
        }
      }
      inside.append(h("p", { class: "muted" }, `This is the file ${dashboard.id}.yaml. Your comments stay when you change tiles on the page.`), box.el);
      if (problem) box.say({ message: `Line ${problem.line}: ${problem.text}`, body: problem });
      else if (unfinished === null) refresh();
      else setTimeout(box.look);
      unfinished = null;
      Object.assign(me, { refresh, settle: box.settle, closed: () => (unfinished = box.unfinished) });
    });
  }

  function gallery(id, where = "right") {
    const words = !id ? "Add a tile" : where === "tab" ? "Add a tab" : "Add a tile beside";
    open("gallery", words, null, (inside) => {
      schema().then(
        ({ tiles }) => {
          inside.replaceChildren(
            h(
              "div",
              { class: "gallery" },
              tiles.map((tile) => h("button", { class: "button", onclick: () => add(tile) }, h("b", {}, tile.label), h("span", { class: "muted" }, tile.about))),
            ),
          );
          inside.querySelector("button")?.focus();
        },
        (error) => inside.replaceChildren(h("p", {}, `${error.message} ${error.hint}`)),
      );
    });

    const add = (type) => addTile(type, id, where);
  }

  /** Adds a new tile of one type, and opens its settings. */
  function addTile(type, id = null, where = "right") {
    const tile = { id: L.newId(), ...fresh(type) };
    if (!change((layout) => (id ? L.add(layout, tile, id, where) : L.addBelow(layout, tile)))) return;
    grid.reveal(tile.id);
    settings(tile.id);
  }

  function settings(id) {
    let asYaml = false;
    open("settings", "Tile settings", id, (inside, me) => {
      const set = (values, key) => {
        change((layout) => {
          const tile = L.find(layout, id);
          for (const name of Object.keys(L.settingsOf(tile))) if (!(name in values)) delete tile[name];
          return Object.assign(tile, values) && layout;
        }, key && `${id} ${key}`);
      };

      async function draw() {
        let about;
        try {
          about = await schema();
        } catch (error) {
          inside.replaceChildren(h("p", {}, `${error.message} ${error.hint}`));
          return;
        }
        if (panel !== me) return;
        const mode = (yes, words) => h("button", { class: "button", "aria-pressed": String(asYaml === yes), onclick: () => ((asYaml = yes), draw().then(() => inside.querySelector(`[aria-pressed="true"]`)?.focus())) }, words);
        const body = h("div", {});
        inside.replaceChildren(h("div", { class: "choice", role: "group", "aria-label": "How to edit" }, mode(false, "Visual"), mode(true, "YAML")), body, ...extras(id));
        me.settle = undefined;
        if (asYaml) {
          const box = yamlBox("Tile as YAML", "", {
            check: (text) => api("POST", "yaml", { do: "tile", text }),
            good({ tile }) {
              if (JSON.stringify(tile) !== JSON.stringify(L.settingsOf(L.find(now.layout, id)))) set(tile, "yaml");
            },
          });
          me.settle = box.settle;
          me.refresh = async () => {
            if (box.busy) return;
            try {
              const { text } = await api("POST", "yaml", { do: "tile", tile: L.settingsOf(L.find(now.layout, id)) });
              if (!box.busy) box.set(text);
            } catch (error) {
              box.say(error);
            }
          };
          body.append(box.el);
          me.refresh();
        } else {
          const form = tileForm({ ...about, feed: ctx.feed, dashboards: ctx.dashboards }, () => L.settingsOf(L.find(now.layout, id)), set);
          me.refresh = form.refresh;
          body.append(form.el);
        }
      }
      draw();
    });
  }

  /** Moving, copying and removing, for people without a mouse. */
  function extras(id) {
    const others = L.places(now.layout).filter((p) => p !== L.placeOf(now.layout, id));
    const own = L.placeOf(now.layout, id);
    const list = own?.tabs ? [own, ...others] : others;
    const to = h("select", { class: "input", id: "move-to", onchange: ways }, list.map((p) => h("option", { value: p.id }, p === own ? "The other tabs here" : L.tilesOf(p).map(titleOf).join(", "))));
    const where = h("select", { class: "input", id: "move-where" });
    /** One tab cannot swap with a whole place, and is already a tab where it is. */
    function ways() {
      const all = [!own?.tabs && ["swap", "Swap with it"], to.value !== own?.id && ["tab", "Add to it as a tab"], ["left", "Left of it"], ["right", "Right of it"], ["above", "Above it"], ["below", "Below it"]];
      where.replaceChildren(...all.filter(Boolean).map(([value, words]) => h("option", { value }, words)));
    }
    ways();
    const go = () => {
      if (change((layout) => L.move(layout, id, to.value, where.value))) {
        grid.reveal(id);
        settings(id);
      }
    };
    return [
      list.length ? h("details", { class: "move" }, h("summary", {}, "Move"), h("label", { for: "move-to" }, "To"), to, h("label", { for: "move-where" }, "How"), where, h("button", { class: "button", onclick: go }, "Move")) : "",
      h("footer", {}, button(null, "Duplicate", () => offer.split(id, "below")), button(null, "Remove", () => offer.remove(id), { class: "button danger" })),
    ];
  }

  /* ----- keys, and leaving ----- */

  function keys(event) {
    if (!(event.ctrlKey || event.metaKey) || event.altKey || document.querySelector("dialog[open]")) return;
    const key = event.key.toLowerCase();
    if (key === "s") {
      event.preventDefault();
      save();
      return;
    }
    // In a text box these undo the typing.
    if (event.target.matches("input:not([type=color]), textarea")) return;
    if (key === "z" || key === "y") {
      event.preventDefault();
      if (key === "y" || event.shiftKey) step(redo, undo);
      else step(undo, redo);
    }
  }
  function unload(event) {
    if (changed()) event.preventDefault();
  }
  addEventListener("keydown", keys);
  addEventListener("beforeunload", unload);

  bar.hidden = false;
  grid.editing(offer);
  show();
  if (dashboard.problem) yaml(dashboard.problem);

  return {
    yaml: () => panel?.kind !== "yaml" && yaml(),
    /** Adds a tile by the name of its type, such as "agent-tasks/task". */
    async add(name) {
      const { tiles } = await schema();
      const type = tiles.find((one) => one.name === name);
      if (type) addTile(type);
    },
    settings: (id) => L.find(now.layout, id) && settings(id),
    escape: () => (panel ? (close(true), true) : false),
    /** The file has another version now. */
    changedElsewhere(other) {
      if (elsewhere === (other !== version)) return;
      elsewhere = other !== version;
      drawBar();
    },
    rename(name) {
      apply({ ...now, name });
    },
    get name() {
      return now.name;
    },
    async leave() {
      if (saving) return false;
      if (!changed()) return true;
      const answer = await ask("Save your changes?", `You changed ${now.name}.`, [["Keep editing", null], ["Throw away", "no", "danger"], ["Save", "yes", "main"]]);
      return answer === "yes" ? save() : answer === "no";
    },
    stop(keep = false) {
      stopped = true;
      if (keep && changed()) drafts.set(draftKey, now);
      removeEventListener("keydown", keys);
      removeEventListener("beforeunload", unload);
      grid.editing(null);
      panel = null;
      aside.hidden = bar.hidden = true;
      aside.replaceChildren();
      bar.replaceChildren();
    },
  };
}

/** A new tile of a type, with something in every setting that it needs. */
function fresh(type) {
  const tile = { type: type.name };
  for (const { name, accepts, required } of type.settings) {
    if (!required) continue;
    if (accepts === "metric") tile[name] = "cpu";
    if (accepts === "metrics") tile[name] = ["cpu", "memp"];
    if (accepts === "address") tile[name] = `tile-${crypto.getRandomValues(new Uint16Array(1))[0].toString(16)}`;
  }
  return tile;
}

const WORDS = { title: "Title", metric: "Reading", metrics: "Readings", history: "Length of history", unit: "Shown as", min: "Start of the scale", max: "End of the scale", on_click: "A click on it", warning: "Warning from", critical: "Critical from", source: "Log", script: "Script", every: "Run every, in seconds", show: "Show", container: "Inside the container", address: "Tile name, used in its address", style: "Style", updated_by: "Updated by", url: "URL" };

/** The settings of one tile as a form, made from what the server accepts. */
function tileForm({ tiles, common, metrics, history: lengths, units, styles, actions, script: usualScript, dashboards, feed }, get, set) {
  const el = h("div", { class: "fields" });
  let drawn = "";

  function field(name, input, words = WORDS[name] ?? name) {
    input.id = `set-${name}`;
    input.classList.add("input");
    return h("div", { class: "field" }, h("label", { for: input.id }, words), input);
  }
  const put = (name, value) => {
    const values = { ...get() };
    if (value === undefined) delete values[name];
    else values[name] = value;
    drawn = JSON.stringify(values);
    set(values, name);
    return values;
  };
  const metricList = (value, empty) => h("select", {}, empty && h("option", { value: "", selected: !value }, empty), metrics.map((name) => h("option", { value: name, selected: name === value }, METRICS[name]?.name ?? name)));
  const number = (value, usual) => h("input", { type: "number", step: "any", value: value ?? "", placeholder: usual ?? "none" });
  const onInput = (input, f) => (input.addEventListener("input", f), input);

  const makers = {
    text(name, value, tile) {
      const input = h("input", { value: value ?? "", maxlength: "60", placeholder: titleOf({ ...tile, title: undefined }) });
      return field(name, onInput(input, () => put(name, input.value.trim() || undefined)));
    },
    number(name, value, tile) {
      const input = number(value, METRICS[tile.metric]?.[name]);
      return field(name, onInput(input, () => input.validity.valid && put(name, input.value === "" ? undefined : Number(input.value))));
    },
    metric(name, value) {
      const input = metricList(value);
      input.addEventListener("change", () => {
        const tile = get();
        delete tile.unit;
        tile[name] = input.value;
        drawn = "";
        set(tile, name);
        draw();
      });
      return field(name, input);
    },
    metrics(name, value = []) {
      return h(
        "fieldset",
        { class: "field" },
        h("legend", {}, "Readings, at most three"),
        metrics.map((metric) => {
          const box = h("input", { type: "checkbox", checked: value.includes(metric), "data-metric": metric });
          box.addEventListener("change", () => {
            const now = get()[name];
            const next = box.checked ? [...now, metric] : now.filter((m) => m !== metric);
            if (next.length < 1 || next.length > 3) {
              box.checked = !box.checked;
              toast(next.length ? "A chart shows at most three readings." : "A chart needs a reading.");
              return;
            }
            put(name, next);
          });
          return h("label", { class: "check" }, box, METRICS[metric]?.name ?? metric);
        }),
      );
    },
    unit(name, value, tile) {
      const all = units[tile.metric] ?? [];
      if (!all.length) return "";
      const words = { free: "What is free", used: "What is used" };
      const input = h("select", {}, h("option", { value: "", selected: !value }, "The usual way"), all.map((n) => h("option", { value: n, selected: n === value }, words[n] ?? n)));
      input.addEventListener("change", () => put(name, input.value || undefined));
      return field(name, input);
    },
    seconds(name, value) {
      const input = h("input", { type: "number", min: "5", max: "86400", step: "1", value: value ?? "", placeholder: get().type === "live" ? "30" : "10" });
      return field(name, onInput(input, () => input.validity.valid && put(name, input.value === "" ? undefined : Number(input.value))));
    },
    script(name, value) {
      const input = h("textarea", { class: "code-input", rows: "9", spellcheck: "false", autocapitalize: "off", wrap: "off", maxlength: "4000" });
      const usual = get().type === "live" ? "" : usualScript;
      input.value = value ?? usual;
      onInput(input, () => put(name, input.value.trim() && input.value !== usual ? input.value : undefined));
      // Whoever writes a script here knows it. The tile asks about all others.
      input.addEventListener("change", () => get()[name] && approve({ script: get()[name] }).catch((error) => toast(error.message)));
      return h("div", {}, field(name, input), h("p", { class: "muted" }, usual ? "It runs with your rights. Lines such as Load=0.4 become figures." : "It runs with your rights. It writes an update as JSON."));
    },
    style(name, value = "text") {
      const input = h("select", {}, styles.map((one) => h("option", { value: one.name, selected: one.name === value }, one.label)));
      input.addEventListener("change", () => put(name, input.value));
      return field(name, input);
    },
    address(name, value = "") {
      const input = h("input", { value, maxlength: "40", placeholder: "my-tile", spellcheck: "false", autocapitalize: "off" });
      input.addEventListener("change", () => {
        input.value = input.value.toLowerCase().replace(/[^a-z0-9-]+/g, "-");
        if (input.value) put(name, input.value);
        else input.value = get()[name];
      });
      return field(name, input);
    },
    feed(name, value = "push") {
      const input = h("select", {}, Object.entries({ push: "A webhook, script or agent", url: "Checking a URL", script: "Running a local script" }).map(([n, words]) => h("option", { value: n, selected: n === value }, words)));
      input.addEventListener("change", () => (put(name, input.value), draw()));
      return field(name, input);
    },
    url(name, value = "") {
      const input = h("input", { type: "url", value, maxlength: "300", placeholder: "https://localhost:9000/status.json" });
      input.addEventListener("change", () => {
        put(name, input.value.trim() || undefined);
        // Whoever writes an address here knows it. The tile asks about all others.
        if (get()[name]) approve({ url: get()[name] }).catch((error) => toast(error.message));
      });
      return field(name, input);
    },
    click(name, value = "") {
      const known = [["", "Does nothing"], ["zoom", "Full screen"], ["terminal", "Opens a terminal"], ["updates", "Shows the updates"], ...dashboards().map((d) => [`dashboard:${d.id}`, `Goes to ${d.name}`])];
      const own = value && !known.some(([n]) => n === value);
      const input = h("select", {}, known.map(([n, words]) => h("option", { value: n, selected: n === value }, words)), h("option", { value: "own", selected: Boolean(own) }, "Something else"));
      const text = h("input", { class: "input", value: own ? value : "", "aria-label": "What a click does", placeholder: "container:films, https://… or service.restart nginx" });
      const both = h("div", { hidden: !own }, text, h("p", { class: "muted" }, "A thing to show, a web address, or an action."));
      input.addEventListener("change", () => {
        both.hidden = input.value !== "own";
        if (both.hidden) put(name, input.value || undefined);
        else text.focus();
      });
      // The server knows what is allowed, and says so before anything is saved.
      text.addEventListener("input", () => put(name, text.value.trim() || undefined));
      return h("div", {}, field(name, input), both);
    },
    history(name, value) {
      const input = h("select", {}, h("option", { value: "", selected: !value }, "Usual (15 min)"), lengths.map((n) => h("option", { selected: n === value }, n)));
      input.addEventListener("change", () => put(name, input.value || undefined));
      return field(name, input);
    },
    show(name, value) {
      const input = h("select", {}, Object.entries({ containers: "Containers", services: "Services" }).map(([n, words]) => h("option", { value: n, selected: n === value }, words)));
      input.addEventListener("change", () => put(name, input.value));
      return field(name, input);
    },
    log(name, value = "selected") {
      const input = logChoice(feed, value);
      input.addEventListener("change", () => put(name, input.value));
      return field(name, input);
    },
    container(name, value) {
      const names = listOf(feed, "container").map((one) => one.name);
      if (value && !names.includes(value)) names.unshift(value);
      const input = h("select", {}, h("option", { value: "", selected: !value }, "None, a shell on the server"), names.map((n) => h("option", { selected: n === value }, n)));
      input.addEventListener("change", () => put(name, input.value || undefined));
      return field(name, input);
    },
    buttons(name, value = []) {
      const targets = { container: () => listOf(feed, "container"), service: () => listOf(feed, "service"), timer: () => timersOf(feed), pool: () => listOf(feed, "pool"), drive: () => listOf(feed, "drive") };
      const op = h("select", { "aria-label": "Action" }, actions.map(({ name: n, label }) => h("option", { value: n }, n.startsWith("server.") ? label : `${n.split(".")[0]}: ${label.toLowerCase()}`)));
      const target = h("select", { "aria-label": "Of what" });
      const fill = () => {
        const list = targets[op.value.split(".")[0]]?.() ?? [];
        target.replaceChildren(...list.map((one) => h("option", {}, one.name)));
        target.hidden = op.value.startsWith("server.");
      };
      op.addEventListener("change", fill);
      fill();
      const change = (next) => (put(name, next.length ? next : undefined), draw());
      const add = () => {
        const one = target.hidden ? op.value : target.value && `${op.value} ${target.value}`;
        if (one && !value.includes(one)) change([...value, one]);
      };
      return h(
        "fieldset",
        { class: "field" },
        h("legend", {}, "Buttons"),
        value.map((one) => h("div", { class: "check" }, h("span", {}, one), h("button", { class: "button small", type: "button", "aria-label": `Remove ${one}`, onclick: () => change(value.filter((n) => n !== one)) }, "Remove"))),
        h("div", { class: "pair" }, op, target),
        h("button", { class: "button", type: "button", onclick: add }, "Add this button"),
      );
    },
    condition(name, value) {
      const metric = metricList(value?.metric, "Always");
      const words = Object.entries({ ups: "UPS is on battery", alerts: "There are unread alerts" });
      metric.options[0].after(...words.map(([one, name]) => h("option", { value: one, selected: one === value }, name)));
      const isWord = () => words.some(([one]) => one === metric.value);
      const is = h("select", { "aria-label": "Above or below" }, ["above", "below"].map((n) => h("option", { selected: n === value?.is }, n)));
      const limit = number(value?.value);
      limit.setAttribute("aria-label", "Value");
      const save = () => put(name, isWord() ? metric.value : metric.value ? { metric: metric.value, is: is.value, value: Number(limit.value) || 0 } : undefined);
      metric.addEventListener("change", () => {
        if (metric.value && !isWord() && limit.value === "") limit.value = METRICS[metric.value]?.warning ?? 0;
        save();
        draw();
      });
      is.addEventListener("change", save);
      limit.addEventListener("input", save);
      const both = h("div", { class: "pair", hidden: !value || isWord() }, is, limit);
      for (const input of [is, limit]) input.classList.add("input");
      return h("div", {}, field(name, metric, "Only show when"), both);
    },
  };

  function draw() {
    const tile = get();
    drawn = JSON.stringify(tile);
    const type = tiles.find((t) => t.name === tile.type);
    const focus = el.contains(document.activeElement) ? document.activeElement.id : null;
    const kind = h("select", {}, !type && h("option", { selected: true }, tile.type), tiles.map((t) => h("option", { value: t.name, selected: t === type }, t.label)));
    kind.addEventListener("change", () => {
      const next = tiles.find((t) => t.name === kind.value);
      const kept = [...common, ...next.settings].map((s) => s.name).filter((name) => name in tile);
      set({ ...fresh(next), ...Object.fromEntries(kept.map((name) => [name, tile[name]])) });
      draw();
    });
    const [title, ...rest] = common;
    // A live tile shows only what goes with the way it is updated.
    const needless = tile.type !== "live" ? [] : { push: ["url", "script", "every"], url: ["script"], script: ["url"] }[tile.updated_by ?? "push"];
    const all = [title, ...(type?.settings ?? []), ...rest].filter((one) => !needless.includes(one.name));
    el.replaceChildren(field("type", kind, "Kind of tile"), ...all.map((s) => makers[s.accepts](s.name, tile[s.name], tile)));
    if (tile.type === "live") el.append(h("button", { class: "button", type: "button", onclick: () => openComposer(get().address, get().style ?? "text") }, "Address, token and test update"));
    if (!type) el.append(h("p", { class: "muted" }, "The plugin of this tile is not here. Its settings are kept, and can be changed as YAML."));
    if (focus) el.querySelector(`#${focus}`)?.focus();
  }

  draw();
  return { el, refresh: () => JSON.stringify(get()) !== drawn && draw() };
}
