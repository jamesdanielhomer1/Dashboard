// What to mark in charts: alerts that began or ended, and what people did to the server. All
// charts of a page share one list.

import { api } from "./api.js";

const ASK_EVERY = 60_000;

/** For each page: { events, from, asked, alerts }. */
const pages = new WeakMap();

/** What is known of the time since `from`. Asks the server for the rest, for the next look. */
export function eventsSince(feed, from) {
  let page = pages.get(feed);
  if (!page) pages.set(feed, (page = { events: [], from: Infinity, asked: -Infinity, alerts: null }));
  const old = performance.now() - page.asked > ASK_EVERY;
  // Time goes on while the page looks at the same length of history.
  const earlier = from < page.from - 1000;
  if (old || earlier || page.alerts !== feed.alerts) load(page, feed, Math.min(from, page.from));
  return page.events.filter(({ at }) => at >= from);
}

async function load(page, feed, from) {
  Object.assign(page, { asked: performance.now(), from, alerts: feed.alerts });
  try {
    page.events = (await api("GET", `happened?from=${Math.floor(from)}`)).events;
  } catch {
    // The chart is right without its marks. They come with a later look.
  }
}
