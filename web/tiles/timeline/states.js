// When things ran, as pieces of a line. Plain data; tested alone.

import { levelOf } from "../../things.js";

const WORST = ["critical", "warning", "busy", "off", "ok"];
const worse = (a, b) => (WORST.indexOf(levelOf(a)) <= WORST.indexOf(levelOf(b)) ? a : b);

/**
 * The pieces between two times: [{ from, to, state }], where `from` is when that state began.
 * `changes` are [time, state] with the oldest first. An empty state means that nobody knows.
 * Pieces too small to see are joined, and the worst state among them is shown.
 */
export function pieces(changes, start, end) {
  const least = (end - start) / 400;
  const found = [];
  changes.forEach(([from, state], i) => {
    const to = Math.min(changes[i + 1]?.[0] ?? end, end);
    if (to <= start || from >= end) return;
    const last = found.at(-1);
    if (last && last.to === from) {
      if (last.state === state) return void (last.to = to);
      const small = (one) => one.state && one.to - Math.max(one.from, start) < least;
      if (state && small(last) && to - from < least) {
        Object.assign(last, { to, state: worse(last.state, state) });
        return;
      }
    }
    found.push({ from, to, state });
  });
  return found.filter((piece) => piece.state);
}

/** What needs a look comes first, then what changed, then the rest. What never ran is left out. */
export function worthShowing(things, start, end) {
  const known = things.map((thing) => ({ ...thing, pieces: pieces(thing.changes, start, end) }));
  const rank = ({ pieces: all }) => Math.min(...all.map(({ state }) => ["critical", "warning"].indexOf(levelOf(state))).map((at) => (at < 0 ? 2 : at)));
  return known
    .filter(({ pieces: all }) => all.some(({ state }) => levelOf(state) !== "off"))
    .toSorted((a, b) => rank(a) - rank(b) || Number(b.pieces.length > 1) - Number(a.pieces.length > 1) || a.name.localeCompare(b.name));
}
