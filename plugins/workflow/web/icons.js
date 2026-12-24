// The icons of this page: line drawings on a 24 by 24 grid, like those of the dashboard.

const SVG = "http://www.w3.org/2000/svg";

const PATHS = {
  brain: "M12 5a3 3 0 0 0-5.8-1A3 3 0 0 0 4 8.6a3.5 3.5 0 0 0 .6 6A3.5 3.5 0 0 0 9 19.8 2.7 2.7 0 0 0 12 17zM12 9h3l2-2M12 14h4l2 2M15 11.5h4M18.5 6a.7.7 0 1 0 0-.1M19.5 17a.7.7 0 1 0 0-.1",
  user: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 7a3 3 0 1 0 0 6 3 3 0 0 0 0-6M6.5 18.5c1-2.3 3-3.5 5.5-3.5s4.5 1.2 5.5 3.5",
  gear: "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6M10 3h4l.6 2.7 1.7 1 2.6-.9 2 3.4-2 1.8v2l2 1.8-2 3.4-2.6-.9-1.7 1L14 21h-4l-.6-2.7-1.7-1-2.6.9-2-3.4 2-1.8v-2l-2-1.8 2-3.4 2.6.9 1.7-1z",
  db: "M4 6c0-1.7 3.6-3 8-3s8 1.3 8 3-3.6 3-8 3-8-1.3-8-3v12c0 1.7 3.6 3 8 3s8-1.3 8-3V6M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3",
  sliders: "M5 3v8M5 15v6M12 3v4M12 11v10M19 3v11M19 18v3M2.5 15h5M9.5 7h5M16.5 18h5",
  phone: "M7 2.5h10a1 1 0 0 1 1 1v17a1 1 0 0 1-1 1H7a1 1 0 0 1-1-1v-17a1 1 0 0 1 1-1M11 18h2",
  note: "M4 4h16v10l-6 6H4zM14 20v-6h6",
  group: "M4 7V4h3M10 4h4M17 4h3v3M20 10v4M20 17v3h-3M14 20h-4M7 20H4v-3M4 14v-4",
  check: "M5 12.5l4.5 4.5L19 7",
  alert: "M12 4 2.5 20h19zM12 10v5M12 17.5v.1",
  x: "M6 6l12 12M18 6 6 18",
  plus: "M12 5v14M5 12h14",
  minus: "M5 12h14",
  fit: "M14 4h6v6M20 4l-6 6M10 20H4v-6M4 20l6-6",
  search: "M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13M15.5 15.5 20 20",
  down: "M6 9l6 6 6-6",
  right: "M9 6l6 6-6 6",
  left: "M15 6l-6 6 6 6",
  play: "M7 4.5v15l12-7.5z",
  stop: "M6 6h12v12H6z",
  panel: "M3 4h18v16H3zM15 4v16M8 9l3 3-3 3",
  pen: "M4 20l1-4L16.5 4.5l3 3L8 19z",
  copy: "M8 8h12v12H8zM4 16V4h12",
  trash: "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13",
  code: "M8 7l-5 5 5 5M16 7l5 5-5 5",
  more: "M5 12h.1M12 12h.1M19 12h.1",
  redo: "M20 9H10a6 6 0 0 0 0 12h5M20 9l-5-5M20 9l-5 5",
  undo: "M4 9h10a6 6 0 0 1 0 12H9M4 9l5-5M4 9l5 5",
  tidy: "M3 4h7v6H3zM14 9h7v6h-7zM3 15h7v5H3zM10 7h2v5h2M10 17.5h2V12",
  clock: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M12 7v5l3.5 2",
  lock: "M6 11h12v9H6zM8.5 11V8a3.5 3.5 0 0 1 7 0v3",
  loop: "M4 11a8 8 0 0 1 14-4l2 2M20 4v5h-5M20 13a8 8 0 0 1-14 4l-2-2M4 20v-5h5",
  keys: "M3 6h18v12H3zM7 10h.1M11 10h.1M15 10h.1M17 14h.1M7 14h7",
  list: "M9 6h11M9 12h11M9 18h11M4 6h.5M4 12h.5M4 18h.5",
  term: "M3 5h18v14H3zM7 9l3 3-3 3M12.5 15H17",
  hash: "M5 9h15M4 15h15M10 4 8 20M16 4l-2 16",
  okc: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18M8 12.5l2.8 2.8L16 9.5",
  text: "M5 6V4h14v2M12 4v16M9 20h6",
  layers: "M12 3l9 5-9 5-9-5zM3 13l9 5 9-5",
  shield: "M12 3l7.5 3v5.5c0 4.5-3 8-7.5 9.5-4.5-1.5-7.5-5-7.5-9.5V6z",
  cam: "M4 7h4l1.5-2.5h5L16 7h4v12H4zM12 10a3 3 0 1 0 0 6 3 3 0 0 0 0-6",
  box: "M12 3l8 4.5v9L12 21l-8-4.5v-9zM4 7.5l8 4.5 8-4.5M12 12v9",
  img: "M3 5h18v14H3zM3 16l5-5 5 5 3-3 5 4M16 9h.1",
  doc: "M6 3h8l4 4v14H6zM14 3v4h4M9 12h6M9 16h6",
  graph: "M9.5 3h5v5h-5zM3 16h5v5H3zM16 16h5v5h-5zM12 8v4M5.5 16v-4h13v4",
  chat: "M4 5h16v11h-9l-4 4v-4H4z",
  bell: "M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15zM10 21h4",
  hook: "M9 13a4 4 0 0 1 0-5.6l2-2A4 4 0 0 1 16.6 11l-1 1M15 11a4 4 0 0 1 0 5.6l-2 2A4 4 0 0 1 7.4 13l1-1",
  tile: "M4 4h7v7H4zM13 4h7v4h-7zM13 10h7v10h-7zM4 13h7v7H4z",
};

/** The icon of each card type. A new type without one gets the icon of its kind. */
const TYPE_ICONS = {
  plan: "list", classify: "brain", embed: "hash", retrieve: "search", generate: "brain",
  code: "code", verify: "okc", summary: "text", ask: "user", approve: "okc", edit: "pen",
  choose: "list", logs: "term", index: "layers", check: "shield", test: "okc", snapshot: "cam",
  update: "box", restart: "loop", command: "term", render: "img", text: "text", log: "term",
  doc: "doc", list: "list", embedding: "hash", graph: "graph", diff: "code", decision: "okc",
  report: "doc", snap: "cam", image: "img", metric: "sliders", chat: "chat", alert: "bell",
  hook: "hook", sched: "clock", notify: "phone", tile: "tile", group: "group", note: "note",
};

const KIND_ICONS = { ai: "brain", human: "user", system: "gear", data: "db", touchpoint: "phone", area: "group" };

export function svg(tag, props, ...children) {
  const el = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(props)) el.setAttribute(name, value);
  el.append(...children);
  return el;
}

export function icon(name) {
  return svg("svg", { viewBox: "0 0 24 24", class: "icon", "aria-hidden": "true" }, svg("path", { d: PATHS[name] }));
}

export const kindIcon = (kind) => icon(KIND_ICONS[kind]);

export const typeIcon = (type) => icon(TYPE_ICONS[type.name] ?? KIND_ICONS[type.kind]);
