// The layout of a dashboard as plain data, in the names of the YAML file:
//   a tile        { type, title, …settings }
//   tiles as tabs { tabs: [tile, …], open_tab }
//   side by side  { columns: [part, …] }, one above the other { rows: [part, …] }
// Any part may have a `size`, its share of the space. On the page each part also has an
// `id`. `from` is its number in the file, so that comments in the file stay with it.
// Nothing here touches the page. A "place" is a tile alone or a set of tabs.

const LISTS = ["columns", "rows", "tabs"];
let made = 0;

export const listOf = (part) => LISTS.find((name) => part[name]);
export const partsOf = (part) => part[listOf(part)] ?? [];
export const isPlace = (part) => !part.columns && !part.rows;
export const tilesOf = (place) => place.tabs ?? [place];

/** Every part, from the top down. */
export function walk(root) {
  return root ? [root, ...partsOf(root).flatMap(walk)] : [];
}
export const places = (root) => (!root ? [] : isPlace(root) ? [root] : partsOf(root).flatMap(places));
export const find = (root, id) => walk(root).find((part) => part.id === id);
export const parentOf = (root, id) => walk(root).find((part) => partsOf(part).some((p) => p.id === id));
/** The place that holds a tile, or is it. */
export const placeOf = (root, id) => places(root).find((place) => place.id === id || tilesOf(place).some((t) => t.id === id));

/** A copy with new ids. It is a new part, so it has no number in the file. */
export function copy(part) {
  const { from: _from, ...rest } = structuredClone(part);
  const list = listOf(rest);
  if (list) rest[list] = rest[list].map(copy);
  return { ...rest, id: newId() };
}
export const newId = () => `p${++made}`;

/** The settings of a tile, without what only the layout needs. */
export function settingsOf({ id: _id, from: _from, size: _size, ...settings }) {
  return settings;
}

/** Gives every part an id. A tile that was already in `old` keeps its id, and so its place on screen. */
export function withIds(root, old = null) {
  if (!root) return null;
  const known = new Map();
  for (const part of walk(old)) {
    const key = JSON.stringify(sorted(bare(part)));
    known.set(key, [...(known.get(key) ?? []), part.id]);
  }
  const name = (part) => {
    const id = known.get(JSON.stringify(sorted(bare(part))))?.shift() ?? newId();
    const list = listOf(part);
    return { ...part, ...(list && { [list]: part[list].map(name) }), id };
  };
  return name(root);
}

const without = (part, names) => {
  const rest = Object.fromEntries(Object.entries(part).filter(([name]) => !names.includes(name)));
  const list = listOf(rest);
  if (list) rest[list] = rest[list].map((p) => without(p, names));
  return rest;
};
const bare = (part) => without(part, ["id", "from", "size", "open_tab"]);
/** What is sent to the server. */
export const toSend = (root) => root && without(root, ["id"]);
/** Whether two layouts say the same. */
export const same = (a, b) => JSON.stringify(sorted(a && without(a, ["id", "from"]))) === JSON.stringify(sorted(b && without(b, ["id", "from"])));

function sorted(value) {
  if (Array.isArray(value)) return value.map(sorted);
  if (!value || typeof value !== "object") return value;
  return Object.fromEntries(Object.keys(value).sort().map((name) => [name, sorted(value[name])]));
}

/** The share of each part. Parts without a size get the average of the others. */
export function weights(parts) {
  const given = parts.map((p) => p.size).filter((size) => size > 0);
  const usual = given.length ? given.reduce((a, b) => a + b) / given.length : 1;
  return parts.map((p) => (p.size > 0 ? p.size : usual));
}

/** Writes shares as parts of 100. Equal shares need no size at all. */
export function setWeights(parts, shares) {
  const all = shares.reduce((a, b) => a + b, 0);
  const equal = shares.every((s) => Math.abs(s - shares[0]) < 1e-6 * all);
  parts.forEach((part, i) => {
    if (equal) delete part.size;
    else part.size = Math.max(0.1, Math.round((shares[i] / all) * 1000) / 10);
  });
}

function takeSizeOf(part, other) {
  if (other.size > 0) part.size = other.size;
  else delete part.size;
  return part;
}

/** Takes out empty parts, and lists that hold one part or a list of the same kind. */
export function tidy(part) {
  if (!part) return null;
  const list = listOf(part);
  if (!list) return part;
  const before = part[list];
  const shares = weights(before);
  const kept = [];
  const sizes = [];
  let merged = before.length === 0;
  before.forEach((child, i) => {
    const done = tidy(child);
    if (!done) {
      merged = true;
      return;
    }
    if (list !== "tabs" && done[list]) {
      const inside = weights(done[list]);
      const all = inside.reduce((a, b) => a + b);
      kept.push(...done[list]);
      sizes.push(...inside.map((s) => (shares[i] * s) / all));
      merged = true;
      return;
    }
    kept.push(done);
    sizes.push(shares[i]);
  });
  if (!kept.length) return null;
  if (kept.length === 1) return takeSizeOf(kept[0], part);
  part[list] = kept;
  if (merged && list !== "tabs") setWeights(kept, sizes);
  if (part.open_tab > kept.length) delete part.open_tab;
  return part;
}

/** Puts `wanted` where `id` is, with the size of that place. */
function replace(root, id, wanted) {
  const old = find(root, id);
  const parent = parentOf(root, id);
  takeSizeOf(wanted, old);
  if (!parent) return wanted;
  const list = partsOf(parent);
  list[list.indexOf(old)] = wanted;
  return root;
}

/** Takes out a tile or a place. */
export function remove(root, id) {
  const parent = parentOf(root, id);
  if (!parent) return root?.id === id ? null : root;
  // The space goes to the others in the proportions they had.
  takeOut(parent, partsOf(parent).findIndex((p) => p.id === id));
  return tidy(root);
}

/** Takes a part out of its list. `open_tab` counts tabs, so it moves along with its tab. */
function takeOut(parent, at) {
  partsOf(parent).splice(at, 1);
  if (parent.open_tab === at + 1) delete parent.open_tab;
  else if (parent.open_tab > at + 1) parent.open_tab -= 1;
}

export const SIDES = ["left", "right", "above", "below"];

/** Adds a part at a place: as a "tab" there, or on one of its SIDES. */
export function add(root, part, id, where) {
  const target = id && placeOf(root, id);
  if (!root) return part;
  // The place may have gone since the person chose it.
  if (!target) return addBelow(root, part);
  if (where === "tab") {
    const tabs = [...tilesOf(target), ...tilesOf(part)];
    if (target.tabs) {
      target.tabs = tabs;
      return root;
    }
    const holder = { tabs, id: newId() };
    root = replace(root, target.id, holder);
    for (const tile of tabs) delete tile.size;
    return root;
  }
  return beside(root, part, target, where);
}

function beside(root, part, target, where) {
  const list = where === "left" || where === "right" ? "columns" : "rows";
  const first = where === "left" || where === "above";
  const parent = parentOf(root, target.id);
  delete part.size;
  if (parent?.[list]) {
    const parts = parent[list];
    const shares = weights(parts);
    const at = parts.indexOf(target);
    shares[at] /= 2;
    shares.splice(at, 0, shares[at]);
    parts.splice(first ? at : at + 1, 0, part);
    setWeights(parts, shares);
    return root;
  }
  const holder = { [list]: [], id: newId() };
  root = replace(root, target.id, holder);
  delete target.size;
  holder[list] = first ? [part, target] : [target, part];
  return root;
}

/** Adds a part below everything else. */
export function addBelow(root, part, share = 0.3) {
  if (!root) return part;
  delete part.size;
  if (root.rows) {
    const shares = weights(root.rows);
    const all = shares.reduce((a, b) => a + b);
    root.rows.push(part);
    setWeights(root.rows, [...shares, (all * share) / (1 - share)]);
    return root;
  }
  const holder = { rows: [root, part], id: newId() };
  delete root.size;
  setWeights(holder.rows, [1 - share, share]);
  return holder;
}

/** Two places change places. Each spot keeps its size. */
export function swap(root, a, b) {
  const [one, two] = [placeOf(root, a), placeOf(root, b)];
  if (!one || !two || one === two) return root;
  const [p, q] = [parentOf(root, one.id), parentOf(root, two.id)];
  const [i, j] = [partsOf(p).indexOf(one), partsOf(q).indexOf(two)];
  const [sizeOne, sizeTwo] = [{ size: one.size }, { size: two.size }];
  partsOf(p)[i] = takeSizeOf(two, sizeOne);
  partsOf(q)[j] = takeSizeOf(one, sizeTwo);
  return root;
}

/** Moves a tile or a place to another place: "swap", "tab" or one of the SIDES. */
export function move(root, id, to, where) {
  const target = placeOf(root, to);
  if (!target || !find(root, id)) return root;
  if (where === "swap") return swap(root, id, to);
  const own = placeOf(root, id);
  // A tile can leave its tabs for a spot beside them, but a place cannot go beside itself.
  if (own === target && (where === "tab" || own.id === id)) return root;
  const part = find(root, id);
  const parent = parentOf(root, id);
  const list = partsOf(parent);
  if (parent.tabs) {
    takeOut(parent, list.indexOf(part));
  } else {
    // Its spot is taken out afterwards, because taking it out first could move the target.
    list[list.indexOf(part)] = takeSizeOf({ rows: [], id: newId() }, part);
  }
  return tidy(add(root, part, target.id, where));
}

/** Smallest [width, height] of a part. `least` gives it for one tile, and `shown` filters. */
export function minOf(part, gap, least, shown) {
  if (isPlace(part)) {
    const all = tilesOf(part).filter(shown).map(least);
    return [Math.max(0, ...all.map((m) => m[0])), Math.max(0, ...all.map((m) => m[1]))];
  }
  const all = partsOf(part).filter((p) => isShown(p, shown)).map((p) => minOf(p, gap, least, shown));
  const gaps = gap * Math.max(0, all.length - 1);
  const sum = (i) => all.reduce((total, m) => total + m[i], gaps);
  const most = (i) => Math.max(0, ...all.map((m) => m[i]));
  return part.columns ? [sum(0), most(1)] : [most(0), sum(1)];
}

export const isShown = (part, shown) => places(part).some((place) => tilesOf(place).some(shown));

/** Divides `length` by weight without going below any smallest size, if there is room at all. */
export function share(length, shares, least) {
  const result = [];
  const free = new Set(shares.keys());
  const total = () => [...free].reduce((sum, i) => sum + shares[i], 0);
  let left = length;
  for (;;) {
    const small = [...free].find((i) => (left * shares[i]) / total() < least[i] - 0.01);
    if (small === undefined) break;
    result[small] = least[small];
    left -= least[small];
    free.delete(small);
  }
  const rest = total();
  for (const i of free) result[i] = (left * shares[i]) / rest;
  const all = result.reduce((a, b) => a + b, 0);
  return all > length + 0.5 ? result.map((size) => (size * length) / all) : result;
}

/**
 * Where everything goes in a box. Returns { places: Map id → box, splits: [...] }, where a
 * split is the gap between two parts of a list, with what is needed to move it.
 */
export function arrange(root, box, gap, least, shown) {
  const found = new Map();
  const splits = [];
  function put(part, { x, y, width, height }) {
    if (isPlace(part)) {
      found.set(part.id, { x, y, width, height });
      return;
    }
    const wide = Boolean(part.columns);
    const all = weights(partsOf(part));
    const parts = partsOf(part).filter((p) => isShown(p, shown));
    const shares = parts.map((p) => all[partsOf(part).indexOf(p)]);
    const smallest = parts.map((p) => minOf(p, gap, least, shown)[wide ? 0 : 1]);
    const length = (wide ? width : height) - gap * (parts.length - 1);
    const sizes = share(length, shares, smallest);
    let at = wide ? x : y;
    parts.forEach((p, i) => {
      put(p, wide ? { x: at, y, width: sizes[i], height } : { x, y: at, width, height: sizes[i] });
      at += sizes[i];
      if (i < parts.length - 1) {
        const spot = wide ? { x: at, y, width: gap, height } : { x, y: at, width, height: gap };
        splits.push({ key: `${p.id}/${parts[i + 1].id}`, wide, box: spot, list: part.id, parts: parts.map((q) => q.id), sizes, smallest, i });
      }
      at += gap;
    });
  }
  if (root && isShown(root, shown)) put(root, box);
  return { places: found, splits };
}

/** Moves a split by some pixels, and writes the new sizes. */
export function moveSplit(root, { list, parts, sizes, smallest, i }, by) {
  const now = [...sizes];
  const both = now[i] + now[i + 1];
  const [low, high] = [Math.min(now[i], smallest[i]), both - Math.min(now[i + 1], smallest[i + 1])];
  now[i] = Math.max(low, Math.min(high, now[i] + by));
  now[i + 1] = both - now[i];
  const all = partsOf(find(root, list));
  // Hidden parts keep their share beside the ones on screen.
  const old = weights(all);
  const seen = parts.map((id) => all.findIndex((p) => p.id === id));
  const [before, after] = [seen.reduce((sum, at) => sum + old[at], 0), now.reduce((a, b) => a + b)];
  seen.forEach((at, n) => (old[at] = (now[n] / after) * before));
  setWeights(all, old);
  return root;
}

/** The closest place in a direction ("left", "right", "above", "below"), or undefined. */
export function neighbour(boxes, id, way) {
  const from = boxes.get(id);
  if (!from) return undefined;
  const wide = way === "left" || way === "right";
  const [near, far, side, length] = wide ? ["x", "width", "y", "height"] : ["y", "height", "x", "width"];
  const back = way === "left" || way === "above";
  let best;
  for (const [other, box] of boxes) {
    if (other === id) continue;
    const away = back ? from[near] - (box[near] + box[far]) : box[near] - (from[near] + from[far]);
    const overlap = Math.min(from[side] + from[length], box[side] + box[length]) - Math.max(from[side], box[side]);
    if (away < -1 || overlap <= 0) continue;
    if (!best || away < best.away - 1 || (away < best.away + 1 && overlap > best.overlap)) best = { other, away, overlap };
  }
  return best?.other;
}
