// What a workflow is and what can be done to it, as plain data. Nothing here touches the page,
// so it is all tested alone, in ../tests/model.test.js.

export const GRID = 10;
export const snap = (value) => Math.round(value / GRID) * GRID;

/** A readable id that is not taken: "Read the log" gives "read-the-log". */
export function newId(name, taken) {
  const plain = name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+/, "").slice(0, 40).replace(/-+$/, "") || "card";
  let id = plain;
  for (let n = 2; taken.has(id); n++) id = `${plain}-${n}`;
  return id;
}

const ids = (flow) => new Set(flow.cards.map((card) => card.id));
export const find = (flow, id) => flow.cards.find((card) => card.id === id);
export const isArea = (card) => card.type === "group" || card.type === "note";
export const before = (flow, id) => flow.cards.filter((card) => card.to?.includes(id));
export const after = (flow, id) => (find(flow, id)?.to ?? []).map((to) => find(flow, to)).filter(Boolean);
export const lines = (flow) => flow.cards.flatMap((card) => (card.to ?? []).map((to) => ({ from: card.id, to })));

export function addCard(flow, type, at, user) {
  const card = { id: newId(isArea({ type: type.name }) ? type.name : type.title, ids(flow)), type: type.name, name: type.title, at: at.map(snap) };
  if (type.kind === "human") card.who = user;
  if (type.name === "group") card.size = [360, 260];
  if (type.name === "note") card.size = [200, 120];
  flow.cards.push(card);
  return card;
}

/** Draws a line. Gives the reason if it cannot. */
export function connect(flow, from, to) {
  const [a, b] = [find(flow, from), find(flow, to)];
  if (!a || !b || from === to || isArea(a) || isArea(b)) return "Those two cannot be connected.";
  if (a.to?.includes(to)) return "Those two are already connected.";
  a.to = [...(a.to ?? []), to];
  return null;
}

export function disconnect(flow, from, to) {
  const card = find(flow, from);
  if (card) card.to = (card.to ?? []).filter((id) => id !== to);
}

export function removeCards(flow, gone) {
  flow.cards = flow.cards.filter((card) => !gone.has(card.id));
  for (const card of flow.cards) if (card.to) card.to = card.to.filter((id) => !gone.has(id));
}

/** Adds copies of cards, a little lower, with the lines between them. Gives the new ids. */
export function addCopies(flow, cards) {
  const taken = ids(flow);
  const names = new Map();
  for (const card of cards) {
    const id = newId(isArea(card) ? card.type : card.name, taken);
    taken.add(id);
    names.set(card.id, id);
  }
  for (const card of cards) {
    const copy = structuredClone(card);
    copy.id = names.get(card.id);
    copy.to = (card.to ?? []).filter((id) => names.has(id)).map((id) => names.get(id));
    if (card.at) copy.at = card.at.map((value) => value + 40);
    flow.cards.push(copy);
  }
  return new Set(names.values());
}

/** The smallest box around some boxes, or null for none. */
export function bounds(boxes) {
  if (!boxes.length) return null;
  const x = Math.min(...boxes.map((box) => box.x));
  const y = Math.min(...boxes.map((box) => box.y));
  const w = Math.max(...boxes.map((box) => box.x + box.w)) - x;
  const h = Math.max(...boxes.map((box) => box.y + box.h)) - y;
  return { x, y, w, h };
}

const holds = (area, box) => {
  const [x, y] = [box.x + box.w / 2, box.y + box.h / 2];
  return x > area.x && x < area.x + area.w && y > area.y && y < area.y + area.h;
};

/** The ids of everything that moves along with a group. */
export function inside(group, boxes) {
  const area = boxes.get(group);
  const small = (box) => box.w * box.h < area.w * area.h;
  return [...boxes].filter(([id, box]) => id !== group && small(box) && holds(area, box)).map(([id]) => id);
}

/** The free spot closest to `want`. `taken` are the boxes of the other cards. */
export function freeSpot(want, taken) {
  const hits = (x, y) => taken.some((box) => x < box.x + box.w + 24 && x + want.w + 24 > box.x && y < box.y + box.h + 24 && y + want.h + 24 > box.y);
  for (let ring = 0; ring < 40; ring++) {
    const steps = ring ? [[0, 1], [1, 0], [0, -1], [1, 1], [-1, 0], [-1, 1], [1, -1], [-1, -1]] : [[0, 0]];
    for (const [a, b] of steps) {
      const [x, y] = [want.x + a * ring * 40, want.y + b * ring * 40];
      if (!hits(x, y)) return [snap(x), snap(y)];
    }
  }
  return [snap(want.x), snap(want.y)];
}

/** The corners of a line from the right of one box to the left of another, around the others. */
export function route(from, to, others) {
  const [x1, y1] = [from.x + from.w + 9, from.y + from.h / 2];
  const [x2, y2] = [to.x - 11, to.y + to.h / 2];
  const side = 18;
  const ways = [];
  if (x2 - x1 >= side * 2) {
    for (const x of [(x1 + x2) / 2, x1 + side, x2 - side]) ways.push([[x1, y1], [x, y1], [x, y2], [x2, y2]]);
  }
  const heights = [Math.max(from.y + from.h, to.y + to.h) + 20, Math.min(from.y, to.y) - 20];
  if (to.y > from.y + from.h) heights.unshift((from.y + from.h + to.y) / 2);
  if (from.y > to.y + to.h) heights.unshift((to.y + to.h + from.y) / 2);
  for (const y of heights) ways.push([[x1, y1], [x1 + side, y1], [x1 + side, y], [x2 - side, y], [x2 - side, y2], [x2, y2]]);
  const cost = (way) => {
    let sum = way.length * 12;
    for (let i = 1; i < way.length; i++) {
      const [[ax, ay], [bx, by]] = [way[i - 1], way[i]];
      const [left, right] = [Math.min(ax, bx), Math.max(ax, bx)];
      const [top, bottom] = [Math.min(ay, by), Math.max(ay, by)];
      sum += right - left + bottom - top;
      for (const box of others) {
        // Going through a card is worse than any way around it
        if (right > box.x + 2 && left < box.x + box.w - 2 && bottom > box.y + 2 && top < box.y + box.h - 2) sum += 3000;
      }
    }
    return sum;
  };
  return ways.reduce((best, way) => (cost(way) < cost(best) ? way : best));
}

/** The corners as an SVG path, with each corner rounded. */
export function pathOf(way) {
  let path = `M${way[0]}`;
  for (let i = 1; i < way.length - 1; i++) {
    const [a, b, c] = [way[i - 1], way[i], way[i + 1]];
    const [l1, l2] = [Math.hypot(b[0] - a[0], b[1] - a[1]), Math.hypot(c[0] - b[0], c[1] - b[1])];
    const r = Math.min(9, l1 / 2, l2 / 2);
    if (r < 0.5) {
      path += `L${b}`;
      continue;
    }
    const near = (p, length) => [b[0] + ((p[0] - b[0]) / length) * r, b[1] + ((p[1] - b[1]) / length) * r];
    path += `L${near(a, l1)}Q${b} ${near(c, l2)}`;
  }
  return `${path}L${way.at(-1)}`;
}

/** Where to look from so that everything shows. Cards stay readable if `first`, from the left. */
export function viewOf(all, width, height, first) {
  if (!all) return { x: width / 2, y: height / 2, z: 1 };
  const [left, top] = [24, 34];
  const [w, h] = [width - left * 2, height - top - 62];
  const whole = Math.max(0.15, Math.min(w / all.w, h / all.h, 1));
  if (first && whole < 0.8) {
    const z = Math.min(1, Math.max(0.68, h / all.h));
    const y = all.h * z < h ? top + (h - all.h * z) / 2 : top;
    return { z, x: left + 10 - all.x * z, y: y - all.y * z };
  }
  return { z: whole, x: left + (w - all.w * whole) / 2 - all.x * whole, y: top + (h - all.h * whole) / 2 - all.y * whole };
}

const meaning = ({ at, size, edited_by, ...rest }) => JSON.stringify(rest);

/** A person's change takes the name of the agent off the cards that are different now. */
export function clearMarks(old, flow) {
  const was = new Map(old.cards.map((card) => [card.id, meaning(card)]));
  for (const card of flow.cards) if (card.edited_by && was.get(card.id) !== meaning(card)) delete card.edited_by;
}

/** Sets a value of a card, or takes it out if it is empty. */
export function put(holder, name, value) {
  if (value === "" || value === null || (Array.isArray(value) && !value.length)) delete holder[name];
  else holder[name] = value;
}

/** What a run waits for, first what nobody knows the end of. */
export function waitsFor(run) {
  const waiting = (state) => run.workflow.cards.filter((card) => run.steps[card.id]?.state === state);
  return [...waiting("unknown"), ...waiting("needs_you")];
}

export const isOver = (run) => ["done", "failed", "stopped"].includes(run.state);

/** What the cards before one gave in this run, as { name, text }. */
export function inputs(run, id) {
  return before(run.workflow, id)
    .map((card) => ({ name: card.name, text: run.steps[card.id]?.result ?? "" }))
    .filter(({ text }) => text.trim());
}

const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;

/** One sentence about how much a person is asked, and how much changes. */
export function sentence(flow, types) {
  const count = (test) => flow.cards.filter((card) => test(types.get(card.type))).length;
  const people = count((type) => type.kind === "human");
  const risky = count((type) => type.changes);
  const times = people === 1 ? "once" : people === 2 ? "twice" : `${people} times`;
  const first = people ? `A person steps in ${times}` : "No person steps in";
  return `${first}, and ${risky ? `${plural(risky, "step changes", "steps change")} the server` : "nothing changes the server"}.`;
}

/** The time of day, with the date only if it is not today. `at` is in milliseconds. */
export function when(at, now = new Date()) {
  const date = new Date(at);
  const time = date.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  if (date.toDateString() === now.toDateString()) return time;
  return `${date.toLocaleDateString("en-GB", { day: "numeric", month: "short" })} ${time}`;
}
