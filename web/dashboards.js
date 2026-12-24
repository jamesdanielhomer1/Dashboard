// The page of a signed-in person: a tab for each dashboard, the tiles, and the way into edit
// mode. The dashboards are files on the server, which others may change at the same time.

import { accountButton } from "./account.js";
import { api } from "./api.js";
import { ask, askText, h, icon, openDialog, setText, toast } from "./dom.js";
import { startEditor } from "./editor.js";
import { duration } from "./format.js";
import { createGrid } from "./grid.js";
import * as L from "./layout.js";
import { connect, Feed } from "./live.js";
import { createFrames, openPlugins, plugins, readPlugins } from "./plugins.js";
import { ACTIVE_EVERY, FILES_EVERY } from "./settings.js";
import { modeButton, openThemes, useTheme } from "./theme.js";

const KEYS = [
  ["1 to 9", "Open a dashboard or plugin"],
  ["P", "Plugins"],
  ["E", "Start or finish editing"],
  ["Z", "Show one tile in full screen, or all again"],
  ["Escape", "Leave full screen, or close the panel"],
  ["Arrows", "While editing: go to another tile, or move the edge you are on"],
  ["Shift and arrows", "While editing: move the tile"],
  ["Enter", "While editing: tile settings"],
  ["S and D", "While editing: split to the right, or down"],
  ["X", "While editing: remove the tile"],
  ["Ctrl Z, Ctrl Shift Z", "While editing: undo and redo"],
  ["Ctrl S", "While editing: save"],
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

  const nav = h("nav", { "aria-label": "Dashboards" });
  const bar = h("div", { class: "editbar", role: "toolbar", "aria-label": "Editing", hidden: true });
  const notices = h("div", { class: "notices", role: "status" });
  const main = h("main");
  const aside = h("aside", { hidden: true });
  const link = h("span", { role: "status" });
  const up = h("span");
  const pen = h("button", { class: "button", "aria-label": "Edit", onclick: () => edit() }, icon("pen"), h("span", {}, "Edit"));
  const look = h("button", { class: "button square", "aria-label": "Look", title: "Look", onclick: themes }, icon("brush"));
  const frames = createFrames(server.user, byNumber);
  root.replaceChildren(
    h(
      "div",
      { class: "shell" },
      h("header", { class: "top" }, nav, h("div", { class: "right" }, pen, look, modeButton(() => (update(), frames.relook())), accountButton(server, ended))),
      bar,
      notices,
      h("div", { class: "middle" }, main, frames.el, aside),
      h("footer", { class: "foot" }, h("span", {}, `${server.user}@${server.system.hostname}`), up, h("button", { onclick: openPlugins }, "Plugins"), h("button", { onclick: showKeys }, "Keys"), link),
    ),
  );
  const grid = createGrid(main, { feed, server, stale, openPlugin: (id, what) => goPlugin(id, what) });
  const fail = (error) => toast(`${error.message} ${error.hint ?? ""}`);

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
      if (JSON.stringify(answer.theme) !== JSON.stringify(list.theme) && !document.querySelector("dialog[open]")) useTheme(answer.theme);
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
    editor = null;
    list = { dashboards: [], themes: [], theme: null, ignored: [] };
    show({ id: "", version: "", ...error.body.overview });
  }

  /* ----- the top bar ----- */

  function drawTabs() {
    const focus = nav.contains(document.activeElement) ? document.activeElement.dataset.key : null;
    const shown = unreachable ? [{ id: "", name: here.name }] : list.dashboards;
    const name = (d) => (editor && d.id === here.id ? editor.name : d.name);
    const tabs = shown.map((d) =>
      h("a", { href: `#${d.id}`, "data-key": d.id, "aria-current": d.id === here?.id && !plugin ? "page" : null, class: d.problem ? "wrong" : "", draggable: "false", onclick: go }, name(d)),
    );
    const own = plugins()
      .filter((p) => p.tab)
      .map((p) => h("a", { href: `#${PLUGIN}${p.id}`, "data-key": PLUGIN + p.id, "aria-current": p.id === plugin ? "page" : null, class: `plugin ${p.problem ? "wrong" : ""}`, draggable: "false", onclick: go }, p.name));
    const more = here && !unreachable && !plugin && h("button", { class: "button square", "data-key": "more", "aria-label": `More for ${here.name}`, title: "Rename, copy, move or delete", onclick: menu }, icon("more"));
    const add = !unreachable && h("button", { class: "button square", "data-key": "add", "aria-label": "Add a dashboard", title: "Add a dashboard", onclick: create }, icon("plus"));
    nav.replaceChildren(h("div", { class: "pages" }, tabs), ...[more, add, own.length > 0 && h("div", { class: "pages", role: "group", "aria-label": "Plugins" }, own)].filter(Boolean));
    if (focus) nav.querySelector(`[data-key="${focus}"]`)?.focus();
    nav.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest", inline: "nearest" });
    pen.hidden = !here || Boolean(plugin) || Boolean(unreachable) || Boolean(editor);
    look.hidden = Boolean(unreachable);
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
    if (!editor || !tab || event.button !== 0) return;
    const start = event.clientX;
    dragged = false;
    const move = (now) => {
      if (!dragged && Math.abs(now.clientX - start) < 6) return;
      dragged = true;
      tab.classList.add("held");
      const others = [...tab.parentNode.children].filter((el) => el !== tab);
      const next = others.find((el) => now.clientX < el.getBoundingClientRect().left + el.offsetWidth / 2);
      if (next !== tab.nextElementSibling) tab.parentNode.insertBefore(tab, next ?? null);
    };
    const end = () => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", end);
      removeEventListener("pointercancel", end);
      tab.classList.remove("held");
      if (dragged) order([...tab.parentNode.children].map((el) => el.dataset.key));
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

  function menu() {
    const at = list.dashboards.findIndex((d) => d.id === here.id);
    const ids = list.dashboards.map((d) => d.id);
    const shift = (by) => {
      ids.splice(at + by, 0, ...ids.splice(at, 1));
      return order(ids);
    };
    openDialog(here.name, (close) => {
      const item = (words, action, props = {}) => h("button", { class: "button", onclick: () => (close(), action()), ...props }, words);
      return h(
        "div",
        { class: "menu" },
        item("Rename", rename),
        item("Make a copy", duplicate),
        item("Move the tab left", () => shift(-1), { disabled: at <= 0 }),
        item("Move the tab right", () => shift(1), { disabled: at >= ids.length - 1 }),
        item("Delete", remove, { class: "button danger", disabled: ids.length < 2 }),
        h("p", { class: "muted" }, `File: ${list.folder}/dashboards/${here.id}.yaml`),
      );
    });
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
    openThemes(list, (answer) => (answer ? take(answer) : refresh()));
  }

  /* ----- editing ----- */

  function edit() {
    if (editor || !here || plugin || unreachable) return;
    editor = startEditor(here, {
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

  function finish() {
    if (!editor) return;
    editor.stop();
    editor = null;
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
    setText(link, feed.last === 0 ? "Connecting" : stale() ? "Connection lost, trying again" : "Live");
    link.className = stale() ? "lost" : "live";
    const { started } = server.system;
    setText(up, started && feed.last ? `up ${duration(feed.serverNow(performance.now()) - started)}` : "");
    grid.update();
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
    if (event.ctrlKey || event.metaKey || event.altKey || event.defaultPrevented) return;
    if (document.querySelector("dialog[open]") || event.target.matches?.("input, select, textarea")) {
      if (event.key === "Escape" && editor && !document.querySelector("dialog[open]")) editor.escape();
      return;
    }
    const key = event.key.toLowerCase();
    if (key === "escape") {
      if (grid.zoomed) grid.zoom();
      else editor?.escape();
    } else if (key === "z" && !editor) grid.zoom();
    else if (key === "e") {
      event.preventDefault();
      if (!editor) edit();
      else if (await editor.leave()) {
        if (!editor) return;
        finish();
        show(here);
      }
    } else if (key === "p") openPlugins();
    else byNumber(key);
  }
  function byNumber(key) {
    const all = [...list.dashboards.map((d) => d.id), ...plugins().filter((p) => p.tab).map((p) => PLUGIN + p.id)];
    const next = /^[1-9]$/.test(key) && all[Number(key) - 1];
    if (next) leaveFor(next);
  }
  addEventListener("keydown", keys);
  addEventListener("popstate", moved);

  function showKeys() {
    openDialog("Keys", () => h("dl", { class: "keys" }, KEYS.flatMap(([key, words]) => [h("dt", {}, key), h("dd", {}, words)])));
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
    removeEventListener("popstate", moved);
    editor?.stop(true);
    grid.stop();
    frames.stop();
    for (const dialog of document.querySelectorAll("dialog")) dialog.close();
    useTheme(null);
  };
}
