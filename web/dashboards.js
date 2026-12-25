// The page of a signed-in person: a tab for each dashboard, the tiles, and the way into edit
// mode. The dashboards are files on the server, which others may change at the same time.

import { accountButton } from "./account.js";
import { createDesk, forgetCommands, openCommands } from "./agents.js";
import { createAlerts } from "./alerts.js";
import { api } from "./api.js";
import { act } from "./doing.js";
import { ask, askText, h, icon, openDialog, setText, toast } from "./dom.js";
import { startEditor } from "./editor.js";
import { duration } from "./format.js";
import { createGrid } from "./grid.js";
import * as L from "./layout.js";
import { connect, Feed } from "./live.js";
import { closeMenu, openMenu } from "./menu.js";
import { closePanel, isOpen, panelsIn } from "./panel.js";
import { createFrames, openPlugins, plugins, readPlugins } from "./plugins.js";
import { entriesOf, openSearch } from "./search.js";
import { openSecurity } from "./security.js";
import { ACTIVE_EVERY, EDITING_EVERY, FILES_EVERY } from "./settings.js";
import { openThemes, switchMode, useTheme } from "./theme.js";
import { KIND_NAMES, listOf, split } from "./things.js";
import { startTile, titleOf } from "./tiles/frame.js";
import { parts } from "./tiles/actions/tile.js";
import { closeTerminals } from "./tiles/terminal/tile.js";
import { openUpdates } from "./updates.js";
import { createView, viewOf } from "./view.js";

const KEYS = [
  ["Ctrl K", "Search and commands. Enter opens the web page of a service"],
  ["1 to 9", "Switch tab"],
  ["Shift + arrows", "Move between tiles"],
  ["[ and ]", "Previous or next tab in a tile"],
  ["Z", "Full screen tile"],
  ["L", "Follow the selection on or off"],
  ["/", "Filter the tile in use"],
  ["T", "Terminal. Shift Esc leaves it"],
  ["A", "Alerts"],
  ["P", "Plugins"],
  ["C", "Commands"],
  ["E", "Edit layout"],
  ["Arrows, Enter", "Go to a tile, or its settings, while editing"],
  ["S and D", "Split right or down, while editing"],
  ["X", "Remove tile, while editing"],
  ["Ctrl Z, Ctrl Shift Z", "Undo, redo layout change"],
  ["Ctrl S", "Save the layout"],
  ["W", "Wall display"],
  ["?", "This list"],
  ["Esc", "Close or go back"],
];

/** What the address says before the id of a plugin. */
const PLUGIN = "plugin/";

/** Shows everything. `ended(message)` runs when the session is over. Returns a function that takes it down. */
export function showDashboards(root, server, ended) {
  const feed = new Feed();
  feed.sources = server.sources;
  const stale = () => feed.isStale(performance.now());
  /** What the server listed last: { dashboards, themes, theme, … }. */
  let list = { dashboards: [], themes: [], theme: null, ignored: [] };
  /** The dashboard on screen, as the server gave it. */
  let here = null;
  let editor = null;
  /** The id of the plugin on screen, in place of a dashboard. */
  let plugin = null;
  /** Set while the person's files cannot be reached. */
  let unreachable = "";
  let gone = false;

  const nav = h("nav", { class: "places", "aria-label": "Dashboards" });
  const bar = h("div", { class: "editbar", role: "toolbar", "aria-label": "Editing", hidden: true });
  const notices = h("div", { class: "notices", role: "status" });
  const requests = h("div", { class: "requests", role: "region", "aria-label": "Requests of agents" });
  const main = h("main");
  const aside = h("aside", { hidden: true });
  /** Style, security, plugins and commands. While it is open, it covers the panel for editing. */
  const side = h("aside", { class: "over", hidden: true });
  panelsIn(side);
  const link = h("span", { role: "status" });
  const up = h("span");
  const picked = h("span", { class: "picked-name" });
  const tool = (picture, name, key, action) => h("button", { class: "button square", "aria-label": name, title: key ? `${name} (${key})` : name, onclick: action }, icon(picture));
  const pen = tool("pen", "Edit layout", "E", () => toggleEdit());
  const find = tool("search", "Search or run", "Ctrl K", search);
  const commands = tool("bolt", "Commands", "C", () => openCommands(feed.desk));
  /** How many requests of agents wait for an answer. */
  const asked = h("b", { hidden: true });
  const screen = tool("screen", "View", "", () => leaveEditing().then((fine) => fine && view.menu(screen)));
  const look = tool("brush", "Style", "", themes);
  const frames = createFrames(server.user, byNumber);
  const account = accountButton(server, {
    security: () => openSecurity(page, signOut),
    log: openMyLog,
    signOut,
    items: () => [
      server.terminal && { name: "Terminal", icon: "terminal", key: "T", run: () => openTerminal() },
      { name: "Style", icon: "brush", disabled: Boolean(unreachable), run: themes },
      { name: "Dashboard as YAML", icon: "code", disabled: Boolean(unreachable) || !here, run: showYaml },
      { name: "Plugins", icon: "plug", key: "P", run: () => showPlugins() },
      { name: "Commands", icon: "bolt", key: "C", run: () => openCommands(feed.desk) },
    ].filter(Boolean),
  });
  root.replaceChildren(
    h(
      "div",
      { class: "shell" },
      h("header", { class: "top" }, nav, h("div", { class: "right" }, find, h("span", { class: "counted" }, commands, asked), screen, look, pen, account)),
      bar,
      notices,
      requests,
      h("div", { class: "middle" }, main, frames.el, side, aside),
      h("footer", { class: "foot" }, h("span", {}, `${server.user}@${server.system.hostname}`), up, picked, link, h("button", { onclick: showKeys }, "Hotkeys")),
    ),
  );
  /** What the tiles share. Selecting a thing in one tile shows it in others. */
  const page = {
    feed,
    server,
    stale,
    picked: null,
    pick(of) {
      page.picked = of;
      showPicked();
      grid.update();
    },
    /** Says that someone is there, for what keeps its keys to itself. */
    active: () => active(),
    openTerminal,
    /** Selects a thing where the dashboards show it, or opens it in a window. */
    async show(of) {
      const place = { container: "containers", service: "services", vm: "admin", pool: "storage", drive: "storage" }[split(of)[0]];
      if (!list.dashboards.some(({ id }) => id === place)) return openThing(of);
      await leaveFor(place);
      page.pick(of);
    },
    openPlugin: (id, what) => goPlugin(id, what),
    openUpdates: (name) => openUpdates(page, name),
    follow: (click, place) => follow(click, place),
    clickWords: (click) => clickWords(click),
    /** Runs an action such as "container.start" on a thing, after the questions it needs. */
    act: (of, op) => actOn(of, op),
    /** Lets a log follow what is selected, or stay with what it shows now. */
    followSelection,
    /** Shows the log of a container or service in a window. */
    openLog: (of) => openThing(of, true),
    /** Starts editing at the settings of a tile. */
    settings(id) {
      edit();
      editor?.settings(id);
    },
  };
  const grid = createGrid(main, page);
  const alerts = createAlerts(page);
  commands.parentElement.after(alerts.button);
  const fail = (error) => toast(`${error.message} ${error.hint ?? ""}`);
  const view = createView(root.firstChild, () => grid.place(), () => {
    const at = list.dashboards.findIndex((d) => d.id === here?.id);
    const next = list.dashboards[(at + 1) % list.dashboards.length]?.id;
    if (!next || next === here?.id) return;
    // Hours of this must not fill the history of the browser.
    history.replaceState(null, "", `#${next}`);
    leaveFor(next, false);
  }, server.timeout_minutes);

  const desk = createDesk(requests, feed, (id) => leaveFor(id));

  /* ----- the files ----- */

  /** Asks what is there, and shows the dashboard again if its file changed. */
  async function refresh() {
    let answer;
    try {
      if (await readPlugins()) pluginsChanged();
    } catch {
      // Without the list, what is on screen stays as it is.
    }
    if (gone) return;
    try {
      answer = await api("GET", "dashboards");
    } catch (error) {
      if (gone) return;
      if (error.body?.overview) offline(error);
      return;
    }
    if (gone) return;
    if (unreachable) {
      unreachable = "";
      here = null;
    }
    await take(answer);
  }

  async function take(answer) {
    if (JSON.stringify(answer) !== JSON.stringify(list)) {
      if (JSON.stringify(answer.theme) !== JSON.stringify(list.theme) && !isOpen("Style")) useTheme(answer.theme);
      list = answer;
      drawTabs();
      drawNotices();
    }
    const asked = decodeURIComponent(location.hash.slice(1));
    if (!plugin && isPlugin(asked)) return goPlugin(asked.slice(PLUGIN.length), null, false);
    const wanted = list.dashboards.find((d) => d.id === asked) ?? list.dashboards.find((d) => d.id === here?.id) ?? list.dashboards[0];
    if (editor) {
      const mine = list.dashboards.find((d) => d.id === here.id);
      editor.changedElsewhere(mine?.version);
      return;
    }
    if (!wanted) {
      here = null;
      grid.show(null);
      return;
    }
    if (wanted.id === here?.id && wanted.version === here.version) return;
    await open(wanted.id);
  }

  let turn = 0;
  async function open(id) {
    const mine = ++turn;
    try {
      const answer = await api("GET", `dashboards/${id}`);
      if (mine === turn && !gone && !editor) show(answer);
    } catch (error) {
      if (mine === turn && !gone && error.status !== 404) fail(error);
    }
  }

  function show(dashboard) {
    const layout = L.withIds(dashboard.layout ?? null, here?.id === dashboard.id ? here.layout : null);
    here = { ...dashboard, layout };
    if (!plugin) document.title = `${here.name} · ${server.system.hostname}`;
    grid.show(layout);
    drawTabs();
    drawNotices();
  }

  /** Without the person's files: the first dashboard, as it came with the program. */
  function offline(error) {
    const words = error.body.unreachable ? `${error.hint}. Signing in again may help.` : error.message;
    if (unreachable === words) return;
    unreachable = words;
    editor?.stop(true);
    if (editor) sayEditing(null);
    editor = null;
    list = { dashboards: [], themes: [], theme: null, ignored: [] };
    show({ id: "", version: "", ...error.body.overview });
  }

  /* ----- the top bar ----- */

  function drawTabs() {
    const focus = nav.contains(document.activeElement) ? document.activeElement.dataset.key : null;
    const shown = unreachable ? [{ id: "", name: here.name }] : list.dashboards;
    const name = (d) => (editor && d.id === here.id ? editor.name : d.name);
    const hint = (i, words = "") => (editor ? "Drag to move" : `${words}${i < 9 ? `Press ${i + 1}` : ""}`);
    const tabs = shown.map((d, i) =>
      h("a", { href: `#${d.id}`, "data-key": d.id, "aria-current": d.id === here?.id && !plugin ? "page" : null, class: d.problem ? "wrong" : "", title: hint(i), draggable: "false", onclick: go, oncontextmenu: d.id && !unreachable && more }, name(d)),
    );
    const own = plugins()
      .filter((p) => p.tab)
      .map((p, i) => h("a", { href: `#${PLUGIN}${p.id}`, "data-key": PLUGIN + p.id, "aria-current": p.id === plugin ? "page" : null, class: `plugin ${p.problem ? "wrong" : ""}`, title: hint(shown.length + i, "Plugin. "), draggable: "false", onclick: go }, icon(p.icon ?? "plug"), p.name));
    const add = !unreachable && h("button", { "data-key": "add", "aria-label": "Add a dashboard or plugin", "aria-haspopup": "menu", title: "Add a dashboard or plugin", onclick: addMenu }, icon("plus"));
    nav.replaceChildren(...tabs, ...own, ...(add ? [add] : []));
    fitTabs();
    if (focus) nav.querySelector(`[data-key="${focus}"]`)?.focus();
    nav.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest", inline: "nearest" });
    pen.hidden = !here || Boolean(plugin) || Boolean(unreachable);
    pen.setAttribute("aria-pressed", String(Boolean(editor)));
    look.hidden = Boolean(unreachable);
    root.firstChild?.classList.toggle("editing", Boolean(editor));
  }

  /** With more tabs than fit, they get narrower before they scroll. */
  function fitTabs() {
    const top = nav.parentNode;
    top.classList.remove("tight");
    top.classList.toggle("tight", nav.scrollWidth > nav.clientWidth + 1);
  }

  function addMenu(event) {
    openMenu(event.currentTarget, [
      { name: "New dashboard", icon: "grid", run: create },
      { name: "Add one from a file", icon: "file", run: upload },
      { name: "Put back what came with the program", icon: "undo", about: "Only the dashboards that are missing", run: putBack },
      { name: "Add a plugin", icon: "plug", run: () => showPlugins(true) },
      null,
      { name: "Manage plugins", icon: "gear", key: "P", run: () => showPlugins() },
    ], { name: "Add" });
  }

  async function putBack() {
    if (!(await leaveEditing())) return;
    try {
      const answer = await api("POST", "pages");
      await take(answer);
      toast(answer.added ? `${answer.added} ${answer.added === 1 ? "dashboard is" : "dashboards are"} back.` : "None of them is missing.");
    } catch (error) {
      fail(error);
    }
  }

  async function go(event) {
    if (event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    if (dragged) return;
    await leaveFor(event.currentTarget.dataset.key);
  }

  /* ----- plugins ----- */

  const isPlugin = (key) => key.startsWith(PLUGIN) && plugins().some((p) => p.tab && PLUGIN + p.id === key);

  /** Shows a plugin in place of the dashboard, which keeps running behind it. */
  async function goPlugin(id, what = null, push = true) {
    if (editor && !(await editor.leave())) return;
    finish();
    if (gone) return;
    if (push && plugin !== id) history.pushState(null, "", `#${PLUGIN}${id}`);
    showPlugin(id, what);
  }
  function showPlugin(id, what = null) {
    plugin = id;
    main.hidden = Boolean(id);
    // A hidden frame would keep the keyboard to itself.
    if (document.activeElement?.tagName === "IFRAME") document.activeElement.blur();
    root.firstChild.classList.toggle("full", Boolean(id));
    frames.show(id, what);
    const name = id ? plugins().find((p) => p.id === id)?.name : here?.name;
    if (name) document.title = `${name} · ${server.system.hostname}`;
    drawTabs();
    if (!id) grid.show(here?.layout ?? null);
  }
  /** One was added, changed or removed. */
  function pluginsChanged() {
    frames.refresh();
    if (plugin) {
      const there = isPlugin(PLUGIN + plugin);
      if (!there) {
        toast("This plugin was switched off or removed.");
        history.replaceState(null, "", `#${here?.id ?? ""}`);
      }
      showPlugin(there ? plugin : null);
    } else drawTabs();
    if (!editor) grid.restart((tile) => tile.type.includes("/"));
  }

  let leaving = false;
  /** Opens another dashboard, after asking about changes that are not saved. */
  async function leaveFor(id, push = true) {
    if (id.startsWith(PLUGIN)) return goPlugin(id.slice(PLUGIN.length), null, push);
    if (plugin) {
      if (push) history.pushState(null, "", `#${id}`);
      if (id !== here?.id) await open(id);
      if (!gone) showPlugin(null);
      return;
    }
    if (id === here?.id || leaving) return;
    if (editor) {
      leaving = true;
      const fine = await editor.leave();
      leaving = false;
      if (gone) return;
      if (!fine) {
        if (!push) history.replaceState(null, "", `#${here.id}`);
        return;
      }
      finish();
    }
    if (push) history.pushState(null, "", `#${id}`);
    await open(id);
  }
  /** Back and Forward in the browser, or another name typed in the address. */
  const moved = () => {
    const id = decodeURIComponent(location.hash.slice(1)) || list.dashboards[0]?.id;
    if (isPlugin(id ?? "") || list.dashboards.some((d) => d.id === id)) leaveFor(id, false);
  };

  let dragged = false;
  /** In edit mode a tab can be dragged to another spot. */
  nav.addEventListener("pointerdown", (event) => {
    const tab = event.target.closest("a:not(.plugin)");
    const mine = () => [...nav.querySelectorAll("a:not(.plugin)")];
    if (!editor || !tab || event.button !== 0) return;
    const start = event.clientX;
    dragged = false;
    const move = (now) => {
      if (!dragged && Math.abs(now.clientX - start) < 6) return;
      dragged = true;
      tab.classList.add("held");
      const others = mine().filter((el) => el !== tab);
      const next = others.find((el) => now.clientX < el.getBoundingClientRect().left + el.offsetWidth / 2) ?? others.at(-1)?.nextElementSibling;
      if (next !== tab.nextElementSibling && next !== tab) nav.insertBefore(tab, next ?? null);
    };
    const end = () => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", end);
      removeEventListener("pointercancel", end);
      tab.classList.remove("held");
      if (dragged) order(mine().map((el) => el.dataset.key));
      setTimeout(() => (dragged = false));
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", end);
    addEventListener("pointercancel", end);
  });

  async function order(tabs) {
    try {
      await take(await api("PUT", "choices", { tabs }));
    } catch (error) {
      fail(error);
      drawTabs();
    }
  }

  async function create() {
    const name = await askText("New dashboard", "Name", "", "Create");
    if (!name) return;
    if (editor && !(await editor.leave())) return;
    finish();
    try {
      const { text } = await api("POST", "yaml", { do: "arrange", name, layout: null });
      const made = await api("POST", "dashboards", { text });
      await added(made, list.dashboards.length);
      edit();
    } catch (error) {
      fail(error);
    }
  }

  /** The menu of one tab, opened with the other mouse button, a long press or the menu key. */
  async function more(event) {
    event.preventDefault();
    const { key } = event.currentTarget.dataset;
    const box = event.currentTarget.getBoundingClientRect();
    const spot = { x: event.clientX || box.left, y: event.clientY || box.bottom };
    if (key !== here?.id || plugin) await leaveFor(key);
    if (key === here?.id && !plugin && !gone) menu(spot);
  }

  function menu(spot) {
    const at = list.dashboards.findIndex((d) => d.id === here.id);
    const ids = list.dashboards.map((d) => d.id);
    const shift = (by) => {
      ids.splice(at + by, 0, ...ids.splice(at, 1));
      return order(ids);
    };
    openMenu(spot, [
      { name: "Rename", icon: "pen", run: rename },
      { name: "Duplicate", icon: "plus", run: duplicate },
      { name: "Save as a file", icon: "file", about: `${here.id}.yaml`, run: download },
      { name: "Move left", icon: "undo", disabled: at <= 0, run: () => shift(-1) },
      { name: "Move right", icon: "redo", disabled: at >= ids.length - 1, run: () => shift(1) },
      null,
      { name: "Delete", icon: "close", danger: true, disabled: ids.length < 2, run: remove },
    ], { name: here.name });
  }

  /** Gives the file as it is on the server, with its comments. */
  function download() {
    const address = URL.createObjectURL(new Blob([here.text], { type: "application/yaml" }));
    h("a", { href: address, download: `${here.id}.yaml` }).click();
    setTimeout(() => URL.revokeObjectURL(address), 10_000);
  }

  /** Adds a dashboard from a file on this device. The server checks it like any other. */
  function upload() {
    const input = h("input", { type: "file", accept: ".yaml,.yml,application/yaml" });
    input.addEventListener("change", async () => {
      const [file] = input.files;
      if (!file || (editor && !(await editor.leave()))) return;
      finish();
      try {
        const made = await api("POST", "dashboards", { text: await file.text() });
        await added(made, list.dashboards.length);
        toast(`${made.name} is added.`);
      } catch (error) {
        toast(`${file.name} was not added. ${error.message} ${error.hint ?? ""}`, 12_000);
      }
    });
    input.click();
  }

  async function rename() {
    const name = await askText("Rename the dashboard", "Name", editor?.name ?? here.name, "Rename");
    if (!name) return;
    if (editor) {
      editor.rename(name);
      drawTabs();
      return;
    }
    try {
      const { text } = await api("POST", "yaml", { do: "arrange", text: here.text, name, layout: L.toSend(here.layout) });
      show(await api("PUT", `dashboards/${here.id}`, { version: here.version, text }));
      await refresh();
    } catch (error) {
      fail(error);
    }
  }

  async function duplicate() {
    if (editor && !(await editor.leave())) return;
    finish();
    try {
      const { text } = await api("POST", "yaml", { do: "arrange", text: here.text, name: `${here.name.slice(0, 35)} copy`, layout: L.toSend(here.layout) });
      const made = await api("POST", "dashboards", { text });
      await added(made, list.dashboards.findIndex((d) => d.id === here.id) + 1);
    } catch (error) {
      fail(error);
    }
  }

  /** Opens a new dashboard and gives its tab a place. */
  async function added(made, at) {
    const ids = list.dashboards.map((d) => d.id);
    history.pushState(null, "", `#${made.id}`);
    show(made);
    await order([...ids.slice(0, at), made.id, ...ids.slice(at)]);
  }

  async function remove() {
    if (!(await ask(`Delete ${here.name}?`, "Are you sure? The file is kept in .local/state/mainlib/deleted in your home folder.", [["Keep", false], ["Delete", true, "danger"]]))) return;
    try {
      const answer = await api("DELETE", `dashboards/${here.id}`);
      finish();
      history.replaceState(null, "", location.pathname);
      here = null;
      await take(answer);
    } catch (error) {
      fail(error);
    }
  }

  function themes() {
    openThemes(list, server.user, (answer) => (answer ? take(answer) : refresh()));
  }

  const showPlugins = (adding = false) =>
    openPlugins(page, refresh, async (type) => {
      await goEdit();
      editor?.add(type).catch(fail);
    }, adding);

  async function showYaml() {
    await goEdit();
    editor?.yaml();
  }

  /** What this person did, in a window. */
  function openMyLog() {
    showTiles("My action log", [startTile({ type: "audit" }, page)]);
  }

  async function signOut(path) {
    if (editor && !(await editor.leave())) return;
    try {
      await api("POST", path);
    } catch (error) {
      if (error.status !== 401) return fail(error);
    }
    ended(path === "logout" ? "You are signed out." : "You are signed out everywhere.");
  }

  async function followSelection(id) {
    if (editor || unreachable) return;
    const mine = here;
    const layout = structuredClone(mine.layout);
    const tile = L.find(layout, id);
    if ((tile.source ?? "selected") !== "selected") delete tile.source;
    else tile.source = grid.showing(id) ?? "all";
    try {
      const { text } = await api("POST", "yaml", { do: "arrange", text: mine.text, name: mine.name, layout: L.toSend(layout) });
      const saved = await api("PUT", `dashboards/${mine.id}`, { version: mine.version, text });
      // In the meantime another dashboard can be on screen, or an editor.
      if (gone || here !== mine || editor) return;
      show(saved);
      toast(tile.source ? "The log stays with this one." : "The log follows what you select.");
    } catch (error) {
      fail(error);
    }
  }

  /* ----- search ----- */

  function search() {
    const places = [...list.dashboards.map((d) => [d.id, d.name, "grid", "dashboard"]), ...plugins().filter((p) => p.tab).map((p) => [PLUGIN + p.id, p.name, p.icon ?? "plug", "plugin"])];
    const tiles = here?.layout && !plugin ? L.places(here.layout).flatMap(L.tilesOf) : [];
    const mine = !unreachable && !editor;
    const commands = () => [
      ...places.map(([id, name, picture, about], i) => ({ name: `Go to ${name}`, about, icon: picture, key: i < 9 && String(i + 1), run: () => leaveFor(id) })),
      ...tiles.map((tile) => ({ name: `Show tile: ${titleOf(tile)}`, about: "tile", icon: "grid", run: () => (grid.reveal(tile.id), grid.focus(tile.id)) })),
      ...(here && mine ? [{ name: "Edit layout", key: "E", icon: "pen", run: () => goEdit() }, { name: `Rename, copy, move or delete ${here.name}`, about: "dashboard", icon: "grid", run: () => menu({ x: innerWidth / 2 - 100, y: 80 }) }, { name: "Dashboard as YAML", about: "dashboard", icon: "code", run: showYaml }] : []),
      ...(unreachable ? [] : [{ name: "New dashboard", about: "dashboard", icon: "plus", run: create }, { name: "Add a dashboard from a file", about: "dashboard", icon: "file", run: upload }, { name: "Style", about: "colours and fonts", icon: "brush", run: themes }]),
      { name: "Switch light or dark", about: "style", icon: "moon", run: switchMode },
      ...(server.terminal ? [{ name: "Terminal", key: "T", icon: "terminal", run: () => openTerminal() }] : []),
      { name: "Updates: what changes", about: "system", icon: "up", run: () => openUpdates(page) },
      { name: "Security and sessions", about: "account", icon: "shield", run: () => openSecurity(page, signOut) },
      { name: "Alerts", key: "A", icon: "bell", run: alerts.open },
      { name: "My action log", about: "account", icon: "list", run: openMyLog },
      { name: "Log of everything", about: "log", icon: "log", run: () => openThing("all") },
      { name: "Log of the kernel", about: "log", icon: "log", run: () => openThing("kernel") },
      { name: "Plugins", key: "P", icon: "plug", run: () => showPlugins() },
      { name: "Add a plugin", about: "system", icon: "plug", run: () => showPlugins(true) },
      { name: "Commands", key: "C", icon: "bolt", run: () => openCommands(feed.desk) },
      { name: "Hotkeys", key: "?", icon: "keys", run: showKeys },
      ...view.names.map(([one, name]) => ({ name: `View: ${name}`, about: "view", key: one === "wall" && "W", icon: "screen", run: () => leaveEditing().then((fine) => fine && view.choose(one)) })),
      { name: "Restart server", about: "system", icon: "restart", run: () => actOn("server", "server.reboot") },
      { name: "Shut down server", about: "system", icon: "power", run: () => actOn("server", "server.shutdown") },
      { name: "Log out", about: "account", icon: "user", run: () => signOut("logout") },
    ];
    openSearch(() => entriesOf(feed, openThing, commands(), undefined, actOn));
  }

  async function goEdit() {
    if (plugin) await leaveFor(here.id);
    edit();
  }

  /** One thing or one log in a window, for when no tile shows it. Tiles that follow the selection go along. */
  function openThing(of, log = false) {
    const [kind, name] = split(of);
    if (name) page.pick(of);
    const tiles = [
      ...(name && !log ? [startTile({ type: "detail", of }, page)] : []),
      ...(["vm", "pool", "drive"].includes(kind) ? [] : [startTile({ type: "logs", source: of }, page)]),
    ];
    showTiles(name && !log ? KIND_NAMES[kind] : titleOf({ type: "logs", source: of }), tiles);
  }

  /** Tiles in a window, for as long as it is open. */
  function showTiles(title, tiles) {
    const { dialog } = openDialog(title, () => h("div", { class: "thing" }, tiles.map((tile) => tile.el)), { wide: true });
    const timer = setInterval(() => tiles.forEach((tile) => tile.update()), 1000);
    dialog.addEventListener("close", () => {
      clearInterval(timer);
      for (const tile of tiles) tile.stop();
    });
  }

  /** What a click on a tile does, in words. */
  function clickWords(click) {
    const [kind, name] = split(click);
    if (/^https?:/.test(click)) return `Open ${click}`;
    if (kind === "dashboard") return `Go to ${list.dashboards.find((d) => d.id === name)?.name ?? name}`;
    return { terminal: "Open a terminal", updates: "Show the updates" }[click] ?? (KIND_NAMES[kind] ? `Show ${name}` : `Do ${click}`);
  }

  /** Does what `on_click` of a tile says. The server checked the words when the file was saved. */
  function follow(click, place) {
    const [kind, name] = split(click);
    if (/^https?:/.test(click)) window.open(click, "_blank", "noopener,noreferrer");
    else if (click === "zoom") grid.zoom(place);
    else if (click === "updates") openUpdates(page);
    else if (click === "terminal") server.terminal ? openTerminal() : toast("Terminals are switched off on this server.");
    else if (kind === "dashboard") list.dashboards.some((d) => d.id === name) ? leaveFor(name) : toast(`There is no dashboard called ${name}.`);
    else if (KIND_NAMES[kind]) openThing(click);
    else {
      const { of, op } = parts(click);
      actOn(of, op);
    }
  }

  /** Runs an action, after asking the server what it means. */
  async function actOn(of, op) {
    try {
      const { actions } = await api("GET", `actions?of=${encodeURIComponent(of)}`);
      const offer = actions.find((one) => one.op === op);
      if (offer.why) toast(offer.why);
      else await act({ ...offer, target: split(of)[1] ?? "" });
    } catch (error) {
      fail(error);
    }
  }

  /**
   * A terminal in a window: on the server, or in a "container:films" or "vm:win11". Closing the
   * window keeps the shell for the next time.
   */
  function openTerminal(of = "") {
    const [kind, name] = split(of);
    const settings = { type: "terminal", start: true, ...(name ? { [kind]: name } : {}) };
    const tile = startTile(settings, page);
    const { dialog } = openDialog(titleOf(settings), () => h("div", { class: "thing terminal-window" }, tile.el), { wide: true });
    // Escape belongs to the shell while someone types there.
    dialog.addEventListener("cancel", (event) => document.activeElement?.matches(".keys-in") && event.preventDefault());
    dialog.addEventListener("close", () => tile.stop());
  }

  /* ----- editing ----- */

  /** Tells the server that someone edits, so that agents wait. */
  let editing = null;
  function sayEditing(id) {
    clearInterval(editing);
    editing = id && setInterval(() => sayEditing(id), EDITING_EVERY);
    api("PUT", "editing", { dashboard: id }).catch(() => {});
  }

  function edit() {
    if (editor || !here || plugin || unreachable) return;
    sayEditing(here.id);
    editor = startEditor(here, {
      feed,
      dashboards: () => list.dashboards,
      grid,
      bar,
      aside,
      user: server.user,
      done(saved) {
        finish();
        if (saved) toast("Saved.");
        if (saved && saved.id !== here.id) history.replaceState(null, "", `#${saved.id}`);
        show(saved ?? here);
        refresh();
      },
    });
    drawTabs();
  }

  /** Ends editing, after asking about changes. Says whether it is fine to go on. */
  async function leaveEditing() {
    if (editor && !(await editor.leave())) return false;
    if (editor) {
      finish();
      show(here);
    }
    return !gone;
  }

  function toggleEdit() {
    if (editor) leaveEditing();
    else if (viewOf() !== "wall") edit();
  }

  function finish() {
    if (!editor) return;
    editor.stop();
    editor = null;
    sayEditing(null);
    drawTabs();
  }

  /* ----- readings ----- */

  let shownNotices = "";
  function drawNotices() {
    const wrong = list.dashboards.filter((d) => d.problem).map((d) => ({ text: `The file of ${d.name} has a mistake. ${d.id === here?.id && !here.layout ? "There is no earlier version to show." : "The last good version stays on screen."}`, detail: `${d.id}.yaml, line ${d.problem.line}: ${d.problem.text}` }));
    const all = [
      ...feed.notices,
      ...(unreachable ? [{ text: "Your dashboards cannot be reached, so this is the one that comes with the program.", detail: unreachable }] : []),
      ...(list.problem ? [{ text: "Your order of tabs and your theme are not used.", detail: list.problem }] : []),
      ...(list.theme?.problem ? [{ text: "Your theme has a mistake.", detail: `${list.theme.id}.yaml, line ${list.theme.problem.line}: ${list.theme.problem.text}` }] : []),
      ...(list.ignored?.length ? [{ text: "These files are not used. A name has small letters, digits and dashes and ends in .yaml, and there can be 100.", detail: list.ignored.join(", ") }] : []),
      ...wrong,
    ];
    const text = JSON.stringify(all);
    if (text === shownNotices) return;
    shownNotices = text;
    notices.replaceChildren(...all.map((n) => h("p", {}, h("b", {}, n.text), ` ${n.detail}`)));
  }

  function update() {
    drawNotices();
    if (feed.desk) {
      desk.take(feed.desk);
      const waiting = feed.desk.requests.filter((one) => one.state === "waiting").length;
      asked.hidden = waiting === 0;
      asked.textContent = waiting;
      commands.setAttribute("aria-label", waiting ? `Commands, ${waiting} waiting for you` : "Commands");
    }
    alerts.update();
    setText(link, feed.last === 0 ? "Connecting" : stale() ? "Connection lost, trying again" : "");
    link.className = stale() && feed.last ? "lost" : "";
    const { started } = server.system;
    setText(up, started && feed.last ? `up ${duration(feed.serverNow(performance.now()) - started)}` : "");
    // Details and logs have something to show from the start.
    const first = page.picked === null && server.container_logs && listOf(feed, "container")[0];
    if (first) page.pick(`container:${first.name}`);
    else grid.update();
  }

  function showPicked() {
    const name = split(page.picked)[1];
    setText(picked, name ? `selected: ${name}` : "");
  }

  const disconnect = connect(feed, {
    changed: update,
    ended: () => ended("Your session has ended. Sign in again."),
    // The browser does not say why a connection was refused, so ask in a way that does.
    failed: () => api("GET", "sessions").catch(() => {}),
  });

  /* ----- timers and keys ----- */

  // Notices silence, which sends no event of its own.
  let wasStale = true;
  const watch = setInterval(() => {
    // Clicks and keys inside a plugin's frame are not seen here, but the browser says that
    // there were some. The plugin itself cannot claim it.
    if (plugin && navigator.userActivation?.isActive) active();
    if (stale() !== wasStale) {
      wasStale = stale();
      update();
    }
  }, 250);

  let busy = false;
  const files = setInterval(async () => {
    if (busy || document.hidden) return;
    busy = true;
    await refresh();
    busy = false;
  }, FILES_EVERY);

  let told = performance.now();
  const active = () => {
    if (performance.now() - told < ACTIVE_EVERY) return;
    told = performance.now();
    api("POST", "active").catch(() => {});
  };
  const signs = ["pointerdown", "pointermove", "keydown", "wheel", "touchstart"];
  for (const sign of signs) addEventListener(sign, active, { passive: true });

  async function keys(event) {
    const typing = event.target.matches?.("input, select, textarea");
    const wantsSearch = event.key.toLowerCase() === "k" && (event.ctrlKey || event.metaKey) && !event.altKey;
    if (wantsSearch && !document.querySelector("dialog[open]")) {
      event.preventDefault();
      search();
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey || event.defaultPrevented) return;
    if (document.querySelector("dialog[open]") || event.target.matches?.("input, select, textarea")) {
      if (event.key === "Escape" && !document.querySelector("dialog[open]")) closePanel() || editor?.escape();
      return;
    }
    const key = event.key.toLowerCase();
    if (key === "escape") {
      if (closePanel()) return;
      if (grid.zoomed) grid.zoom();
      else editor?.escape();
    } else if (event.shiftKey && key.startsWith("arrow") && !editor && !plugin) {
      event.preventDefault();
      grid.step(event.key);
    } else if ((key === "[" || key === "]") && !plugin) grid.turn(key === "[" ? -1 : 1);
    else if (key === "/") {
      event.preventDefault();
      if (plugin || !grid.filter()) search();
    } else if (key === "l" && !editor && !plugin) {
      if (grid.inUse?.type === "logs") followSelection(grid.inUse.id);
    } else if (key === "?") showKeys();
    else if (key === "a" && !editor) alerts.open();
    else if (key === "w" && !editor) view.choose(viewOf() === "wall" ? "auto" : "wall");
    else if (key === "z" && !editor) grid.zoom();
    else if (key === "c" && !editor) {
      event.preventDefault();
      openCommands(feed.desk);
    } else if (key === "t" && !editor && server.terminal) {
      event.preventDefault();
      openTerminal();
    }
    else if (key === "e") {
      event.preventDefault();
      toggleEdit();
    } else if (key === "p" && !editor) {
      event.preventDefault();
      showPlugins();
    }
    else byNumber(key);
  }
  function byNumber(key) {
    const all = [...list.dashboards.map((d) => d.id), ...plugins().filter((p) => p.tab).map((p) => PLUGIN + p.id)];
    const next = /^[1-9]$/.test(key) && all[Number(key) - 1];
    if (next) leaveFor(next);
  }
  addEventListener("keydown", keys);
  addEventListener("resize", fitTabs);
  addEventListener("popstate", moved);

  function showKeys() {
    openDialog("Hotkeys", (close) => [h("dl", { class: "keys" }, KEYS.flatMap(([key, words]) => [h("dt", {}, h("kbd", {}, key)), h("dd", {}, words)])), h("footer", {}, h("button", { class: "button main", onclick: close }, "Close"))]);
  }

  update();
  refresh();
  return () => {
    gone = true;
    disconnect();
    clearInterval(watch);
    clearInterval(files);
    for (const sign of signs) removeEventListener(sign, active);
    removeEventListener("keydown", keys);
    removeEventListener("resize", fitTabs);
    view.stop();
    closePanel();
    forgetCommands();
    closeMenu();
    removeEventListener("popstate", moved);
    editor?.stop(true);
    clearInterval(editing);
    grid.stop();
    frames.stop();
    for (const dialog of document.querySelectorAll("dialog")) dialog.close();
    closeTerminals();
    useTheme(null);
  };
}
