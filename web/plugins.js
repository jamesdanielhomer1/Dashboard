// Plugins on the page: which ones are here, a sandboxed frame for each one that is open, and
// the messages between a frame and the dashboard. kit.js is the other end of those messages.
// What a frame sends is data from a stranger: it is checked, and never says who is asking.

import { api } from "./api.js";
import { h, openDialog, toast } from "./dom.js";
import { waitBefore } from "./live.js";

/** A page that says nothing for this long after opening is not working. */
const HELLO_WITHIN = 8_000;
const NOTE_EVERY = 2_000;
const LONGEST_NOTE = 200;

/** What the server listed last. Tiles of plugins look here too. */
let list = [];
export const plugins = () => list;
export const pluginOf = (type) => list.find((p) => p.id === type.split("/")[0]);

/** Reads the list again. Says whether it changed. */
export async function readPlugins() {
  const answer = await api("GET", "plugins");
  const changed = JSON.stringify(answer.plugins) !== JSON.stringify(list);
  list = answer.plugins;
  return changed;
}

/** The kinds of tile that plugins add, in the shape of the server's own list. */
export function pluginTiles(from = list) {
  return from.flatMap((plugin) =>
    plugin.tiles.map((tile) => ({
      name: `${plugin.id}/${tile.type}`,
      label: tile.name,
      about: tile.about || `From the plugin ${plugin.name}`,
      settings: tile.settings.map((name) => ({ name, accepts: "text", required: false })),
    })),
  );
}

/** One message from a frame, if it makes sense: [kind, content]. */
export function readMessage(data) {
  if (data === null || typeof data !== "object") return null;
  if (data.hello === true) return ["hello", null];
  if (data.events === true) return ["events", null];
  if (Number.isSafeInteger(data.id) && data.request !== null && typeof data.request === "object") return ["request", data];
  if (typeof data.notify === "string" && data.notify.trim()) return ["notify", data.notify.slice(0, LONGEST_NOTE)];
  if (typeof data.key === "string" && /^[1-9]$/.test(data.key)) return ["key", data.key];
  return null;
}

/** The colours and sizes on screen: light or dark, and what the person's theme sets. */
function look() {
  const page = document.documentElement;
  const style = {};
  for (const name of page.style) if (name.startsWith("--")) style[name] = page.style.getPropertyValue(name);
  return { mode: page.dataset.mode, style };
}

/** Holds the frames. `pressed(key)` runs when a number is pressed inside one. */
export function createFrames(user, pressed) {
  const el = h("div", { class: "frames", hidden: true });
  /** Plugin id → what is open. A frame stays when you go to another tab, so its page goes on. */
  const open = new Map();

  function start(plugin) {
    const frame = h("iframe", { sandbox: "allow-scripts allow-forms", src: `/plugins/${plugin.id}/${plugin.page}`, title: plugin.name });
    const trouble = h("div", { class: "trouble", role: "alert", hidden: true });
    const box = h("div", { class: "frame" }, frame, trouble);
    const me = { plugin, box, frame, ready: false, wants: null, noted: -Infinity };
    const send = (message) => frame.contentWindow?.postMessage(message, "*");
    me.send = send;
    me.look = () => me.ready && send({ look: look() });

    const lost = setTimeout(() => {
      if (me.ready) return;
      trouble.hidden = false;
      trouble.replaceChildren(
        h("p", {}, `${plugin.name} did not start. The rest of the dashboard is fine.`),
        h("button", { class: "button", onclick: () => (stop(plugin.id), show(plugin.id)) }, "Try again"),
        h("p", { class: "muted" }, "To switch it off: ", h("code", {}, `sudo mainlib plugin off ${plugin.id}`)),
      );
    }, HELLO_WITHIN);

    async function ask({ id, request }) {
      let result;
      try {
        result = await api("POST", `plugins/${plugin.id}/ask`, { request });
      } catch (error) {
        result = { ok: false, error: error.message, hint: error.hint, ...error.body };
      }
      send({ reply: id, result });
    }

    const kinds = {
      hello() {
        clearTimeout(lost);
        trouble.hidden = true;
        me.ready = true;
        send({ start: { user, allowed: plugin.allowed, look: look() } });
        if (me.wants) send({ open: me.wants });
        me.wants = null;
      },
      events: () => (me.stopEvents ??= listen(plugin.id, send)),
      request: ask,
      notify(text) {
        if (!plugin.allowed.includes("notify") || performance.now() - me.noted < NOTE_EVERY) return;
        me.noted = performance.now();
        toast(`${plugin.name}: ${text}`);
      },
      key: pressed,
    };
    me.heard = (event) => {
      if (event.source !== frame.contentWindow) return;
      const [kind, content] = readMessage(event.data) ?? [];
      if (kind) kinds[kind](content);
    };
    addEventListener("message", me.heard);
    me.stop = () => {
      clearTimeout(lost);
      removeEventListener("message", me.heard);
      me.stopEvents?.();
      box.remove();
    };
    el.append(box);
    return me;
  }

  function stop(id) {
    open.get(id)?.stop();
    open.delete(id);
  }

  /** Shows one plugin, or none for null. `wants` is something for its page to open. */
  function show(id, wants = null) {
    const plugin = list.find((p) => p.id === id && p.tab);
    el.hidden = !plugin;
    if (plugin && !open.has(id)) open.set(id, start(plugin));
    for (const [other, { box }] of open) box.hidden = other !== id;
    const me = open.get(id);
    if (me && wants) me.ready ? me.send({ open: wants }) : (me.wants = wants);
  }

  const relook = () => open.forEach((me) => me.look());
  addEventListener("themechange", relook);

  return {
    el,
    show,
    relook,
    /** Closes what is no longer here or was updated. */
    refresh() {
      for (const [id, me] of open) {
        const now = list.find((p) => p.id === id);
        if (JSON.stringify(now) !== JSON.stringify(me.plugin)) stop(id);
      }
    },
    stop() {
      removeEventListener("themechange", relook);
      for (const id of [...open.keys()]) stop(id);
    },
  };
}

/** Passes on the events of a plugin, and connects again after a break. Returns a way to stop. */
function listen(id, send) {
  let socket;
  let timer;
  let tries = 0;
  let last = 0;
  let stopped = false;
  function connect() {
    socket = new WebSocket(`wss://${location.host}/api/plugins/${id}/events?since=${last}`);
    socket.onmessage = ({ data }) => {
      tries = 0;
      const event = JSON.parse(data);
      last = event.seq;
      send({ event });
    };
    socket.onclose = () => {
      if (stopped) return;
      send({ event: { type: "lost", data: null } });
      timer = setTimeout(connect, waitBefore(tries++));
    };
  }
  connect();
  return () => {
    stopped = true;
    clearTimeout(timer);
    socket.close();
  };
}

const PERMISSIONS = { tiles: "Fill its own tiles", notify: "Show you short notes" };

/** The window that says which plugins are here. Changing them is done with sudo, at the server. */
export function openPlugins() {
  const command = (text) => h("code", { class: "command" }, text);
  const one = (p) =>
    h(
      "li",
      {},
      h("div", {}, h("b", {}, p.name), " ", h("span", { class: "muted" }, p.version ?? "")),
      h("p", {}, p.problem ? h("span", { class: "bad" }, p.problem) : p.about),
      h("p", { class: "muted" }, p.on ? (p.yours ? "On" : "On, for other people") : "Off", p.program ? `, runs ${p.program} as you${p.network ? "" : ", without network"}` : ""),
      p.permissions?.length ? h("ul", { class: "muted" }, p.permissions.map((name) => h("li", {}, `${PERMISSIONS[name] ?? name}: ${p.allowed.includes(name) ? "yes" : "no"}`))) : "",
      h("p", {}, command(`sudo mainlib plugin ${p.on ? "off" : "on"} ${p.id}`)),
      h("p", {}, command(`sudo mainlib plugin remove ${p.id}`)),
    );
  openDialog(
    "Plugins",
    () => [
      list.length ? h("ul", { class: "plugins" }, list.map(one)) : h("p", {}, "There are no plugins on this server."),
      h("h3", {}, "Add one"),
      h("p", { class: "muted" }, "Plugins affect everyone on this server, so they are added in a terminal, by someone who may use sudo. You see what it does before anything changes."),
      h("p", {}, command("sudo mainlib plugin add FOLDER")),
    ],
    { wide: true },
  );
}
