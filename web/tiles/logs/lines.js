// The lines of one log, kept while the page is open. No page elements here, so it is tested.

import { LINES_KEPT } from "../../settings.js";

const LEVELS = { all: 7, warnings: 4, errors: 3 };

export class Lines {
  list = [];
  /** Goes up with each line, so the page knows what it has drawn. */
  next = 0;
  #fresh = true;

  /** After a break the server sends the last lines again, so the first new ones replace all. */
  restart() {
    this.#fresh = true;
  }

  /** Adds lines from the server. True if the ones before were thrown away. */
  add(lines) {
    const clear = this.#fresh && lines.length > 0;
    if (clear) {
      this.list = [];
      this.#fresh = false;
    }
    for (const line of lines) this.list.push({ ...line, id: this.next++ });
    this.list.splice(0, this.list.length - LINES_KEPT);
    return clear;
  }
}

/** Whether a line passes the chosen level and the words typed. Notes always do. */
export function passes(line, level, word) {
  if (line.note) return true;
  if ((line.level ?? 6) > LEVELS[level]) return false;
  const wanted = word.trim().toLowerCase();
  return !wanted || line.text.toLowerCase().includes(wanted) || Boolean(line.from?.toLowerCase().includes(wanted));
}

/** What a log tile follows: its own source, or what is selected if that has a log. */
export function follows(source, picked) {
  if (source !== "selected") return source;
  return /^(container|service):/.test(picked ?? "") ? picked : "all";
}
