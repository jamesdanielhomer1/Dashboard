// Starts the page: sign-in or dashboard, the frame around every tile, and the footer.
// A tile that fails shows its own error; the others carry on.

import { accountButton, showSignIn, themeButton, useSavedTheme } from "./account.js";
import { api, onSignedOut } from "./api.js";
import { h, setText } from "./dom.js";
import { duration } from "./format.js";
import { connect, Feed } from "./live.js";
import { ACTIVE_EVERY, METRICS, OVERVIEW } from "./settings.js";
import { TILES } from "./tiles/index.js";

const root = document.getElementById("app");
/** Ends whatever is on screen now. */
let leave = () => {};
let signedIn = false;

function gate(message = "") {
  leave();
  leave = () => {};
  signedIn = false;
  document.title = "Sign in";
  showSignIn(root, message, start);
}

async function start() {
  try {
    const server = await api("GET", "capabilities");
    leave();
    signedIn = true;
    leave = dashboard(server);
  } catch (error) {
    if (error.status === 401) return;
    leave();
    root.replaceChildren(
      h("main", { class: "gate" }, h("div", { class: "card" }, h("h1", {}, error.message), h("p", {}, error.hint), h("button", { class: "button main", onclick: start }, "Try again"))),
    );
  }
}

/** Puts one tile in a frame. Returns { el, update, stop }. */
function frame(settings, page, titleShown = true) {
  const tile = TILES[settings.type];
  // What was never here is not a problem. What disappears later is.
  const names = tile.metrics(settings).filter((name) => page.feed.source(name).state !== "absent");
  const status = h("span", { class: "status" });
  const note = h("p", { class: "note problem", role: "status" });
  const body = h("div", { class: "body" });
  const head = h("header", {}, titleShown ? h("h2", {}, settings.title) : "", status);
  const el = h("section", { class: `tile ${settings.type}`, "aria-label": settings.title }, head, note, body);
  let made;

  function fail(error) {
    console.error(settings.title, error);
    made?.stop?.();
    made = undefined;
    body.replaceChildren(
      h("div", { class: "broken", role: "alert" }, h("p", {}, "This tile stopped working. The rest of the dashboard is fine."), h("p", { class: "muted" }, String(error?.message ?? error)), h("button", { class: "button", onclick: begin }, "Try again")),
    );
  }

  function begin() {
    body.replaceChildren();
    try {
      made = tile.create(body, settings, page);
      update();
    } catch (error) {
      fail(error);
    }
  }

  function update() {
    if (!made) return;
    try {
      const problem = names.map((name) => [name, page.feed.source(name)]).find(([, s]) => s.state === "error" || s.state === "absent");
      const words = problem && (problem[1].error ?? "this server no longer reports it");
      setText(note, problem ? `${METRICS[problem[0]].name}: ${words}` : "");
      el.classList.toggle("old", page.stale() || Boolean(problem));
      setText(status, page.stale() ? "Old" : "");
      made.update();
    } catch (error) {
      fail(error);
    }
  }

  begin();
  return { el, update, stop: () => made?.stop?.() };
}

/** Several tiles in one place, one visible at a time. */
function tabbed(list, page) {
  const buttons = list.map((settings, i) =>
    h("button", { role: "tab", id: `tab-${i}`, "aria-controls": "tab-panel", onclick: () => show(i) }, settings.title),
  );
  const holder = h("div", { class: "holder", role: "tabpanel", id: "tab-panel" });
  const tabs = h("div", { class: "tabs", role: "tablist", onkeydown: move }, buttons);
  let current;

  function show(i) {
    current?.stop();
    current = frame(list[i], page, false);
    holder.replaceChildren(current.el);
    holder.setAttribute("aria-labelledby", `tab-${i}`);
    buttons.forEach((button, j) => {
      button.setAttribute("aria-selected", String(i === j));
      button.tabIndex = i === j ? 0 : -1;
    });
  }

  function move(event) {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (!step) return;
    const next = (buttons.indexOf(document.activeElement) + step + buttons.length) % buttons.length;
    show(next);
    buttons[next].focus();
  }

  show(0);
  return { el: h("div", { class: "tabbed" }, tabs, holder), update: () => current.update(), stop: () => current.stop() };
}

/** Whether this server has what a tile needs. */
function offered(settings, sources) {
  const names = TILES[settings.type].metrics(settings);
  const absent = (name) => Object.values(sources).some((s) => s.state === "absent" && s.metrics.includes(name));
  return names.length === 0 || !names.every(absent);
}

/** Turns a layout into elements, and adds every tile to `tiles`. Null if nothing is left. */
function build(layout, page, tiles) {
  if (layout.type || layout.tabs) {
    const list = (layout.tabs ?? [layout]).filter((settings) => offered(settings, page.feed.sources));
    if (!list.length) return null;
    const made = list.length > 1 ? tabbed(list, page) : frame(list[0], page);
    tiles.push(made);
    return made.el;
  }
  const kind = layout.rows ? "rows" : "columns";
  const parts = layout[kind].map((part) => build(part, page, tiles)).filter(Boolean);
  return parts.length ? h("div", { class: kind }, parts) : null;
}

/** Shows the dashboard. Returns a function that takes it down. */
function dashboard(server) {
  const feed = new Feed();
  feed.sources = server.sources;
  const stale = () => feed.isStale(performance.now());
  const page = { feed, server, stale };
  const tiles = [];
  const notices = h("div", { class: "notices", role: "status" });
  const link = h("span", { role: "status" });
  const up = h("span");
  const grid = build(OVERVIEW, page, tiles);
  const updateAll = () => tiles.forEach((tile) => tile.update());

  document.title = `${OVERVIEW.title} · ${server.system.hostname}`;
  root.replaceChildren(
    h(
      "div",
      { class: "shell" },
      h(
        "header",
        { class: "top" },
        h("nav", { "aria-label": "Dashboards" }, h("a", { href: "/", "aria-current": "page" }, OVERVIEW.title)),
        themeButton(updateAll),
        accountButton(server, gate),
      ),
      notices,
      h("main", {}, grid),
      h("footer", { class: "foot" }, h("span", {}, `${server.user}@${server.system.hostname}`), up, link),
    ),
  );

  let shown = "";
  function update() {
    const text = JSON.stringify(feed.notices);
    if (text !== shown) {
      shown = text;
      notices.replaceChildren(...feed.notices.map((n) => h("p", {}, h("b", {}, n.text), ` ${n.detail}`)));
    }
    setText(link, feed.last === 0 ? "Connecting" : stale() ? "Connection lost, trying again" : "Live");
    link.className = stale() ? "lost" : "live";
    const { started } = server.system;
    setText(up, started && feed.last ? `up ${duration(feed.serverNow(performance.now()) - started)}` : "");
    updateAll();
  }

  const disconnect = connect(feed, {
    changed: update,
    ended: () => gate("Your session has ended. Sign in again."),
    // The browser does not say why a connection was refused, so ask in a way that does.
    failed: () => api("GET", "sessions").catch(() => {}),
  });

  // Notices silence, which sends no event of its own.
  let wasStale = true;
  const watch = setInterval(() => {
    if (stale() !== wasStale) {
      wasStale = stale();
      update();
    }
  }, 250);

  let told = performance.now();
  const active = () => {
    if (performance.now() - told < ACTIVE_EVERY) return;
    told = performance.now();
    api("POST", "active").catch(() => {});
  };
  const signs = ["pointerdown", "pointermove", "keydown", "wheel", "touchstart"];
  for (const sign of signs) addEventListener(sign, active, { passive: true });

  update();
  return () => {
    disconnect();
    clearInterval(watch);
    for (const sign of signs) removeEventListener(sign, active);
    for (const tile of tiles) tile.stop();
    for (const dialog of document.querySelectorAll("dialog")) dialog.close();
  };
}

useSavedTheme();
onSignedOut(() => gate(signedIn ? "Your session has ended. Sign in again." : ""));
start();
