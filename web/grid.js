// Puts the tiles of a layout on the screen: in a grid that fills the window, or one below the
// other where there is no room. In edit mode tiles can be dragged, and the gaps between them
// moved. layout.js decides where things go; this only shows it.

import { h, icon, setText, toast } from "./dom.js";
import * as L from "./layout.js";
import { leastOf, offered, startTile, titleOf, wanted } from "./tiles/frame.js";

const STACK_BELOW = 760;
const NUDGE = 24;
const HALF = ["stat", "gauge"];
const WAYS = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "above", ArrowDown: "below" };
const DROP = { swap: "Swap", tab: "Add as a tab", left: "Place left", right: "Place right", above: "Place above", below: "Place below" };

/**
 * `edit` is null, or what edit mode offers:
 *   change(f)            changes the layout with f(root) → root; false if there was no room
 *   settings(id), add(id, where), remove(id), split(id, where)
 */
export function createGrid(main, page) {
  let root = null;
  let edit = null;
  let zoomed = null;
  /** Place id → { el, head, note, holder, tile (what is running), signature }. */
  const shown = new Map();
  /** Split key → element. */
  const splits = new Map();
  /** Place id → id of the tab that is open. */
  const open = new Map();
  /** Tile id → { width, height } that its content turned out to need. */
  const needs = new Map();
  let boxes = new Map();
  let drag = null;
  let visible = "";
  /** The place that was used last. Its title is underlined and its buttons stay in sight. */
  let used = null;
  const empty = h("div", { class: "empty" });

  const isVisible = (tile) => Boolean(edit) || (offered(tile, page.feed) && wanted(tile, page.feed));
  const nameOf = (tile) => titleOf(tile, page.feed);
  // A live tile can get another name.
  const visibleKey = () => L.places(root).flatMap(L.tilesOf).filter(isVisible).map((t) => `${t.id} ${nameOf(t)}`).join();
  const look = (name) => parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name));

  function least(tile) {
    const scale = Math.max(0.92, look("--size") / 14 || 1) * (document.documentElement.dataset.view === "wall" ? 1.25 : 1);
    const [width, height] = leastOf(tile).map((n) => n * scale);
    return [width, Math.max(height, needs.get(tile.id)?.height ?? 0)];
  }

  /** The width the layout needs side by side. */
  const widthOf = (layout) => (layout ? L.minOf(layout, look("--gap"), least, isVisible)[0] : 0);
  const isStack = () => document.documentElement.dataset.view === "phone" || (document.documentElement.dataset.view !== "tiles" && innerWidth < STACK_BELOW) || widthOf(root) > main.clientWidth;

  function openTile(place) {
    const tiles = L.tilesOf(place).filter(isVisible);
    const first = L.tilesOf(place)[(place.open_tab ?? 1) - 1];
    return tiles.find((t) => t.id === open.get(place.id)) ?? tiles.find((t) => t === first) ?? tiles[0];
  }

  /* ----- showing ----- */

  function show(layout) {
    root = layout;
    place();
  }

  function place() {
    passes = 0;
    if (zoomed && !L.placeOf(root, zoomed)) zoomed = null;
    visible = visibleKey();
    const list = L.places(root).filter((p) => L.tilesOf(p).some(isVisible));
    /** Tiles of places that are gone. They may be about to appear in another place. */
    const spare = [];
    for (const [id, it] of shown) {
      if (list.some((p) => p.id === id)) continue;
      if (it.tile) spare.push(it);
      it.el.remove();
      shown.delete(id);
    }
    const stack = isStack();
    main.classList.toggle("stack", stack);
    main.classList.toggle("editing", Boolean(edit));
    main.classList.toggle("zoomed", Boolean(zoomed));
    if (!list.some((p) => p.id === used)) used = list[0]?.id ?? null;

    const gap = look("--gap");
    const width = main.clientWidth;
    const high = root ? L.minOf(root, gap, least, isVisible)[1] : 0;
    const box = { x: 0, y: 0, width, height: Math.max(main.clientHeight, high) };
    const spots = stack ? { places: new Map(), splits: [] } : L.arrange(root, box, gap, least, isVisible);
    boxes = spots.places;

    // On a phone two small tiles fit beside each other. One that is left alone is wide.
    const pairs = new Set();
    const small = (p) => p && HALF.includes(openTile(p).type);
    for (let i = 0; i < list.length; i++) if (small(list[i]) && small(list[i + 1])) pairs.add(list[i].id).add(list[++i].id);

    const focused = document.activeElement;
    list.forEach((p, i) => {
      const it = shown.get(p.id) ?? create(p.id);
      if (main.children[i] !== it.el) main.insertBefore(it.el, main.children[i] ?? null);
      it.el.classList.toggle("zoom", L.placeOf(root, zoomed)?.id === p.id);
      it.el.classList.toggle("used", p.id === used);
      it.el.classList.toggle("half", pairs.has(p.id));
      it.el.tabIndex = edit ? 0 : -1;
      position(it.el, boxes.get(p.id));
      fill(it, p, spare);
    });
    for (const it of spare) it.tile?.run.stop();
    placeSplits(edit && !stack && !zoomed ? spots.splits : []);
    showEmpty(list.length === 0);
    if (focused !== document.activeElement && focused?.isConnected) focused.focus({ preventScroll: true });
    measure();
  }

  function position(el, box) {
    for (const [name, value] of [["left", box?.x], ["top", box?.y], ["width", box?.width], ["height", box?.height]]) {
      el.style[name] = value === undefined ? "" : `${value}px`;
    }
  }

  function create(id) {
    const head = h("header");
    const note = h("p", { class: "note problem", role: "status" });
    const holder = h("div", { class: "holder" });
    const el = h("section", { class: "tile", "data-place": id }, head, note, holder);
    holder.addEventListener("click", (event) => {
      const click = !edit && openTile(L.placeOf(root, id))?.on_click;
      // What can be used in a tile keeps its own clicks.
      // The path also knows what is gone by now, because pressing it drew the tile again.
      const path = event.composedPath();
      const own = path.slice(0, path.indexOf(holder)).some((el) => el.matches?.("a, button, input, select, textarea, label, summary, tr"));
      if (click && !own && getSelection().isCollapsed) page.follow(click, id);
    });
    const use = () => {
      used = id;
      for (const other of shown.values()) other.el.classList.toggle("used", other.id === id);
    };
    el.addEventListener("pointerdown", use);
    el.addEventListener("focusin", use);
    const it = { id, el, head, note, holder, status: h("span", { class: "fault" }), tile: null, signature: "" };
    shown.set(id, it);
    return it;
  }

  /** Shows the open tile of a place. A tile keeps running for as long as its settings are the same. */
  function fill(it, p, spare) {
    const tile = openTile(p);
    const settings = JSON.stringify(L.settingsOf(tile));
    if (it.tile?.id !== tile.id || it.tile.settings !== settings) {
      if (it.tile) spare.push({ tile: it.tile });
      it.tile = null;
      // A tile that moved to another place takes its running part along.
      const from = [...shown.values(), ...spare].find((other) => other !== it && other.tile?.id === tile.id && other.tile.settings === settings);
      if (from) {
        it.tile = from.tile;
        from.tile = null;
      } else {
        needs.delete(tile.id);
        it.tile = { id: tile.id, settings, run: startTile(L.settingsOf(tile), page) };
      }
      it.holder.replaceChildren(it.tile.run.el);
      it.el.setAttribute("aria-label", nameOf(tile));
    }
    heading(it, p, tile);
    it.el.classList.toggle("clicks", !edit && Boolean(tile.on_click));
    status(it);
  }

  function status(it) {
    const { problem, old } = it.tile.run.update();
    setText(it.note, problem);
    setText(it.status, page.stale() ? "Old" : "");
    it.el.classList.toggle("old", old);
  }

  function heading(it, p, active) {
    const tiles = L.tilesOf(p).filter(isVisible);
    const click = !edit && active.on_click;
    const follows = (active.source ?? "selected") === "selected";
    const signature = JSON.stringify([follows, tiles.map((t) => [t.id, nameOf(t)]), active.id, click, Boolean(edit), zoomed, isStack()]);
    if (signature === it.signature) return;
    it.signature = signature;
    const focused = it.head.contains(document.activeElement) ? document.activeElement.dataset : null;
    // The focus goes along to the tab that opens.
    const key = focused?.tile ? active.id : focused?.key;
    const panel = `panel-${p.id}`;
    const several = tiles.length > 1;
    const title = several
      ? h(
          "div",
          { class: "tabs", role: "tablist", "aria-label": "Tiles in this place" },
          tiles.map((t) =>
            h("button", { role: "tab", id: `tab-${t.id}`, "data-key": t.id, "data-tile": t.id, "aria-controls": panel, "aria-selected": String(t === active), tabindex: t === active ? "0" : "-1", onclick: () => choose(p.id, t.id) }, nameOf(t)),
          ),
        )
      : h("h2", {}, nameOf(active));
    for (const [name, value] of [["id", panel], ["role", "tabpanel"], ["aria-labelledby", `tab-${active.id}`]]) {
      if (several) it.holder.setAttribute(name, value);
      else it.holder.removeAttribute(name);
    }
    const name = nameOf(active);
    const tool = (picture, words, action, always) => h("button", { class: `tool ${always ? "always" : ""}`, "data-key": words, "aria-label": `${words}: ${name}`, title: words, onclick: action }, icon(picture));
    const tools = [
      edit && tool("plus", "Add a tab here", () => edit.add(p.id, "tab")),
      edit && !isStack() && tool("right", "Split right (S)", () => edit.split(active.id, "right")),
      edit && !isStack() && tool("down", "Split down (D)", () => edit.split(active.id, "below")),
      edit && tool("gear", "Settings (Enter)", () => edit.settings(active.id)),
      edit && tool("close", "Remove (X)", () => edit.remove(active.id)),
      click && click !== "zoom" && tool("out", page.clickWords(click), () => page.follow(click, p.id)),
      !edit && active.type === "logs" && follows && tool("link", "Follows what you select. Press to stay with this one (L)", () => page.followSelection(active.id), true),
      !edit && active.type === "logs" && !follows && tool("link", "Follow what you select (L)", () => page.followSelection(active.id)),
      !edit && !zoomed && tool("gear", "Settings", () => page.settings(active.id)),
      !edit && tool(zoomed ? "small" : "large", zoomed ? "Leave full screen (Z)" : "Full screen (Z)", () => zoom(p.id)),
    ];
    it.head.replaceChildren(title, it.status, h("div", { class: "tools" }, tools.filter(Boolean)));
    if (key) [...it.head.querySelectorAll("[data-key]")].find((b) => b.dataset.key === key)?.focus();
  }

  function choose(placeId, tileId) {
    open.set(placeId, tileId);
    place();
  }

  function showEmpty(yes) {
    if (!yes) return empty.remove();
    const words = root ? "Nothing here applies to this server right now." : "This dashboard is empty.";
    empty.replaceChildren(h("p", {}, words), edit ? h("button", { class: "button main", onclick: () => edit.add(null, "below") }, icon("plus"), "Add a tile") : h("p", { class: "muted" }, "Choose Edit to add tiles."));
    if (!empty.isConnected) main.append(empty);
  }

  /** Tiles that do not scroll get the height that their content needs. */
  function measure() {
    let again = false;
    for (const it of shown.values()) {
      const body = it.tile?.run.el;
      const most = leastOf(JSON.parse(it.tile?.settings ?? "{}"))[2];
      if (!body || !most || zoomed || main.classList.contains("stack")) continue;
      const width = it.el.clientWidth;
      const known = needs.get(it.tile.id);
      const wanted = Math.min(most, Math.ceil(it.el.offsetHeight - body.clientHeight + body.scrollHeight));
      const more = body.scrollHeight > body.clientHeight + 1 && wanted > it.el.offsetHeight + 1;
      if (!more && known?.width === width) continue;
      if (more) needs.set(it.tile.id, { width, height: wanted });
      else if (known) needs.delete(it.tile.id);
      again ||= more || Boolean(known);
    }
    // A new size can change what fits, but two tiles must never keep pushing each other.
    if (!again || drag || measuring || passes >= 3) return;
    measuring = requestAnimationFrame(() => {
      measuring = 0;
      const before = passes;
      place();
      passes = before + 1;
      measure();
    });
  }
  let measuring = 0;
  let passes = 0;

  /* ----- the gaps between tiles ----- */

  function placeSplits(list) {
    const kept = new Set(list.map((s) => s.key));
    for (const [key, el] of splits) {
      if (kept.has(key)) continue;
      el.remove();
      splits.delete(key);
    }
    for (const split of list) {
      let el = splits.get(split.key);
      if (!el) {
        el = h("div", { class: "split", role: "separator", tabindex: "0", "aria-label": "Move the edge between tiles", onpointerdown: hold, onkeydown: nudge });
        splits.set(split.key, el);
        main.append(el);
      }
      el.split = split;
      el.classList.toggle("wide", split.wide);
      el.setAttribute("aria-orientation", split.wide ? "vertical" : "horizontal");
      const both = split.sizes[split.i] + split.sizes[split.i + 1];
      el.setAttribute("aria-valuenow", String(Math.round((split.sizes[split.i] / both) * 100)));
      position(el, split.box);
    }
  }

  function nudge(event) {
    const { split } = event.currentTarget;
    const by = { ArrowLeft: -NUDGE, ArrowUp: -NUDGE, ArrowRight: NUDGE, ArrowDown: NUDGE }[event.key];
    if (!by) return;
    event.preventDefault();
    event.stopPropagation();
    edit.change((layout) => L.moveSplit(layout, split, by), `split ${split.key}`);
  }

  function hold(event) {
    if (event.button !== 0) return;
    event.preventDefault();
    const el = event.currentTarget;
    const { split } = el;
    const start = split.wide ? event.clientX : event.clientY;
    const before = structuredClone(root);
    drag = { cancel: () => finish(false) };
    el.setPointerCapture(event.pointerId);
    el.classList.add("held");
    let by = 0;
    el.onpointermove = (move) => {
      by = (split.wide ? move.clientX : move.clientY) - start;
      root = L.moveSplit(structuredClone(before), split, by);
      place();
    };
    el.onpointerup = () => finish(true);
    el.onpointercancel = () => finish(false);
    function finish(ok) {
      el.onpointermove = el.onpointerup = el.onpointercancel = null;
      el.classList.remove("held");
      drag = null;
      root = before;
      if (ok && by) edit.change((layout) => L.moveSplit(layout, split, by));
      else place();
    }
  }

  /* ----- dragging a tile by its title ----- */

  main.addEventListener("pointerdown", (event) => {
    const el = event.target.closest(".tile");
    if (!edit || drag || !el || event.button !== 0 || !event.target.closest(".tile > header") || event.target.closest(".tools")) return;
    const p = L.placeOf(root, el.dataset.place);
    // One tab moves alone. The empty part of the title bar moves the whole place.
    const id = event.target.closest("[data-tile]")?.dataset.tile ?? p.id;
    const [startX, startY] = [event.clientX, event.clientY];
    const name = h("div", { class: "dragged" }, nameOf(L.find(root, id).tabs?.[0] ?? L.find(root, id)));
    const target = h("div", { class: "target" });
    let to = null;
    let moving = false;

    function move(now) {
      if (now.pointerId !== event.pointerId) return;
      if (!moving) {
        if (Math.hypot(now.clientX - startX, now.clientY - startY) < 6) return;
        moving = true;
        document.body.append(name);
        document.body.classList.add("dragging");
        main.append(target);
        el.classList.add("ghost");
      }
      name.style.left = `${now.clientX}px`;
      name.style.top = `${now.clientY}px`;
      to = under(now, p, id);
      target.hidden = !to;
      if (!to) return;
      position(target, to.box);
      setText(target, DROP[to.where]);
    }
    function end(now, ok) {
      if (now && now.pointerId !== event.pointerId) return;
      for (const [type, f] of listeners) removeEventListener(type, f, true);
      drag = null;
      name.remove();
      target.remove();
      document.body.classList.remove("dragging");
      el.classList.remove("ghost");
      if (!moving) return;
      // The click that follows would open the tab.
      addEventListener("click", swallow, { capture: true, once: true });
      setTimeout(() => removeEventListener("click", swallow, true));
      if (ok && to) edit.change((layout) => L.move(layout, id, to.id, to.where));
    }
    const swallow = (click) => click.stopPropagation();
    const listeners = [["pointermove", move], ["pointerup", (now) => end(now, true)], ["pointercancel", (now) => end(now, false)]];
    for (const [type, f] of listeners) addEventListener(type, f, true);
    drag = { cancel: () => end(null, false) };
  });

  /** What a tile would do if it were dropped here. */
  function under({ clientX, clientY }, own, id) {
    const el = document.elementsFromPoint(clientX, clientY).find((e) => e.matches(".tile"));
    if (!el || !main.contains(el)) return null;
    const to = el.dataset.place;
    const box = el.getBoundingClientRect();
    const [x, y] = [(clientX - box.left) / box.width, (clientY - box.top) / box.height];
    let where = "swap";
    if (clientY - box.top < 44) where = "tab";
    else if (!isStack() && (x < 0.24 || x > 0.76)) where = x < 0.5 ? "left" : "right";
    else if (y < 0.27 || y > 0.73) where = y < 0.5 ? "above" : "below";
    else if (id !== own.id) where = "tab";
    if (to === own.id && (id === own.id || where === "tab" || where === "swap")) return null;
    const outer = main.getBoundingClientRect();
    const spot = { x: box.left - outer.left + main.scrollLeft, y: box.top - outer.top + main.scrollTop, width: box.width, height: box.height };
    if (where === "left" || where === "right") spot.width /= 2;
    if (where === "above" || where === "below") spot.height /= 2;
    if (where === "right") spot.x += spot.width;
    if (where === "below") spot.y += spot.height;
    return { id: to, where, box: spot };
  }

  /* ----- keys ----- */

  main.addEventListener("keydown", (event) => {
    const el = event.target.closest(".tile");
    if (!el || event.ctrlKey || event.metaKey || event.altKey || event.target.matches("input, select, textarea")) return;
    const id = el.dataset.place;
    if (event.target.matches("[role=tab]") && (event.key === "ArrowLeft" || event.key === "ArrowRight") && !event.shiftKey) {
      const tabs = [...event.target.parentNode.children];
      const next = tabs[(tabs.indexOf(event.target) + (event.key === "ArrowLeft" ? -1 : 1) + tabs.length) % tabs.length];
      event.preventDefault();
      choose(id, next.dataset.tile);
      return;
    }
    if (!edit) return;
    const active = shown.get(id).tile.id;
    const way = WAYS[event.key];
    const onPlace = event.target === el;
    if (way && (onPlace || event.shiftKey)) {
      const other = isStack() ? beside(id, way) : L.neighbour(boxes, id, way);
      event.preventDefault();
      if (!other) return;
      if (event.shiftKey) edit.change((layout) => L.swap(layout, id, other));
      focus(event.shiftKey ? id : other);
    } else if (event.key === "Enter" && onPlace) {
      event.preventDefault();
      edit.settings(active);
    } else if (!event.shiftKey && (event.key === "s" || event.key === "d") && !isStack()) {
      edit.split(active, event.key === "s" ? "right" : "below");
    } else if (event.key === "x" || (event.key === "Delete" && onPlace)) {
      edit.remove(active);
    }
  });

  /** The place that keys are for: the one with the focus, or the last one that was used. */
  const inUse = () => {
    const el = document.activeElement?.closest?.(".tile");
    return shown.get(el?.dataset.place ?? used);
  };

  /** In a stack, up and down are the only ways. */
  function beside(id, way) {
    const list = [...shown.values()].map((it) => it.el).sort((a, b) => a.offsetTop - b.offsetTop);
    const at = list.findIndex((el) => el.dataset.place === id);
    return list[at + (way === "left" || way === "above" ? -1 : 1)]?.dataset.place;
  }

  function focus(id) {
    const p = L.placeOf(root, id);
    shown.get(p?.id)?.el.focus();
  }

  /** Shows one place alone, or everything again. Without an id: the place in use. */
  function zoom(id) {
    const el = document.activeElement?.closest?.(".tile") ?? main.querySelector(".tile:hover");
    if (!zoomed && !(id ?? el)) return;
    zoomed = zoomed ? null : (id ?? el.dataset.place);
    place();
  }

  /* ----- from outside ----- */

  const restyled = () => {
    needs.clear();
    place();
  };
  addEventListener("themechange", restyled);
  const resized = new ResizeObserver(() => place());
  resized.observe(main);

  return {
    show,
    zoom,
    focus,
    place,
    isStack,
    /** Whether a layout still fits side by side. In a stack everything does. */
    fits: (layout) => isStack() || widthOf(layout) <= main.clientWidth,
    get zoomed() {
      return Boolean(zoomed);
    },
    /** Goes to the tile beside the one in use. `key` is an arrow, such as "ArrowLeft". */
    step(key) {
      const from = inUse();
      const next = from ? (isStack() ? beside(from.id, WAYS[key]) : L.neighbour(boxes, from.id, WAYS[key])) : [...shown.keys()][0];
      if (next) focus(next);
    },
    /** Opens the tab before (-1) or after (1) the open one. */
    turn(by) {
      const it = inUse();
      const tiles = it ? L.tilesOf(L.placeOf(root, it.id)).filter(isVisible) : [];
      if (tiles.length < 2) return;
      choose(it.id, tiles[(tiles.findIndex((tile) => tile.id === it.tile.id) + by + tiles.length) % tiles.length].id);
    },
    /** Puts the cursor in the filter of the tile in use. Says whether it has one. */
    filter() {
      const field = inUse()?.holder.querySelector("input[type=search]");
      field?.focus();
      return Boolean(field);
    },
    /** The open tile of the place in use: its id and settings. */
    get inUse() {
      const it = inUse();
      return it?.tile && L.find(root, it.tile.id);
    },
    /** What a log tile shows now, such as "container:films". */
    showing: (id) => [...shown.values()].find((it) => it.tile?.id === id)?.tile.run.showing,
    /** Opens the tab of a tile. */
    reveal(id) {
      const p = L.placeOf(root, id);
      if (!p) return;
      if (p.tabs) choose(p.id, id);
      shown.get(p.id)?.el.scrollIntoView({ block: "nearest" });
    },
    editing(offer) {
      drag?.cancel();
      edit = offer;
      zoomed = null;
      place();
    },
    /** Starts the open tiles again that `which(settings)` picks. */
    restart(which) {
      for (const it of shown.values()) {
        if (!it.tile || !which(JSON.parse(it.tile.settings))) continue;
        it.tile.run.stop();
        it.tile = null;
        it.signature = "";
      }
      place();
    },
    /** Runs after every reading. */
    update() {
      if (drag) return;
      if (visible !== visibleKey()) place();
      else for (const it of shown.values()) status(it);
      // Words that just arrived may need another line.
      passes = 0;
      measure();
    },
    stop() {
      drag?.cancel();
      resized.disconnect();
      removeEventListener("themechange", restyled);
      cancelAnimationFrame(measuring);
      for (const it of shown.values()) {
        it.tile?.run.stop();
        it.el.remove();
      }
      shown.clear();
      for (const el of splits.values()) el.remove();
      splits.clear();
      empty.remove();
    },
  };
}

export const noRoom = () => toast("There is no room for another tile side by side. Put it below, or add it as a tab.");
