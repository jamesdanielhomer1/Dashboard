// Live readings. `Feed` keeps what arrived, and `connect` keeps the connection to the
// server open, catching up on what was missed after a break.

import { KEPT_HERE, LONGEST_WAIT, METRICS, RECONNECT_AFTER, STALE_AFTER, TRAIL } from "./settings.js";

export class Feed {
  at = [];
  values = Object.fromEntries(Object.keys(METRICS).map((name) => [name, []]));
  sources = {};
  /** The last readings of each container by name, and of virtual machines as "vm:NAME": { cpu: [], memory: [] }. */
  trails = new Map();
  notices = [];
  /** What agents asked for and did. Null until the server said it. */
  desk = null;
  /** What needs attention, and the rules for it. Null until the server said it. */
  alerts = null;
  /** The live tiles by their address: { kind, data, began, ended, updated, problem }. */
  live = {};
  /** When the last reading arrived, on this device's own clock. */
  arrived = -Infinity;

  /** Takes one event from the server. */
  take(event, now) {
    if (event.topic === "desk") this.desk = event.data;
    if (event.topic === "alerts") this.alerts = event.data;
    if (event.topic === "live") {
      // Only what changed is sent, and null for what is gone.
      const all = Object.entries({ ...this.live, ...event.data });
      this.live = Object.fromEntries(all.filter(([, one]) => one));
    }
    if (event.topic !== "metrics") return;
    if (event.type === "state") {
      // Only what changed is sent.
      this.sources = { ...this.sources, ...event.data.sources };
      this.notices = event.data.notices;
      const { containers, vms } = event.data.sources ?? {};
      this.#follow(containers?.details, "");
      this.#follow(vms?.details?.map((vm) => ({ ...vm, memory: vm.used })), "vm:");
      return;
    }
    const many = event.type === "readings";
    // The server's clock was set back, so the times kept here no longer fit.
    if (many && event.data.again) {
      this.at = [];
      for (const name of Object.keys(this.values)) this.values[name] = [];
    }
    const at = many ? event.data.at : [event.seq];
    // The first list after a restart of the server may be empty or overlap what is here.
    const first = at.findIndex((t) => t > this.last);
    if (first < 0) return;
    this.at.push(...at.slice(first));
    for (const name of Object.keys(this.values)) {
      const values = event.data.values[name];
      this.values[name].push(...(many ? values.slice(first) : [values]));
    }
    const old = this.at.findIndex((t) => t > this.last - KEPT_HERE);
    if (old > 0) {
      this.at.splice(0, old);
      for (const list of Object.values(this.values)) list.splice(0, old);
    }
    this.arrived = now;
  }

  /** `start` comes before the names of this kind. */
  #follow(things, start) {
    if (!things) return;
    const before = this.trails;
    const others = [...before].filter(([key]) => key.startsWith("vm:") !== (start === "vm:"));
    this.trails = new Map([
      ...others,
      ...things.map(({ name, cpu, memory }) => {
        const old = before.get(start + name) ?? { cpu: [], memory: [] };
        // One that is off starts again, so that its line never joins two runs.
        const add = (list, value) => (value === null || value === undefined ? [] : [...list, value].slice(-TRAIL));
        return [start + name, { cpu: add(old.cpu, cpu), memory: add(old.memory, memory) }];
      }),
    ]);
  }

  /** Server time of the newest reading. */
  get last() {
    return this.at.at(-1) ?? 0;
  }

  /** The server's clock now, worked out from the newest reading. Null before the first one. */
  serverNow(now) {
    if (!this.at.length) return null;
    return this.last + Math.max(0, now - this.arrived);
  }

  isStale(now) {
    return now - this.arrived > STALE_AFTER;
  }

  /** The newest value, or null if the newest reading has none. */
  value(name) {
    return this.values[name].at(-1) ?? null;
  }

  /** The last value there was, for showing greyed out beside an error. */
  lastKnown(name) {
    return this.values[name].findLast((v) => v !== null) ?? null;
  }

  /** A source by its name, or the one behind a metric: { state, error, details }. */
  source(name) {
    const found = this.sources[name] ?? Object.values(this.sources).find((s) => s.metrics.includes(name));
    return found ?? { state: "starting", details: null };
  }

  /** The reading at a time in the last hour, or null if there is none close to it. */
  near(name, at) {
    const i = this.at.findIndex((t) => t >= at);
    const time = this.at[i];
    return i < 0 || time - at > STALE_AFTER ? null : this.values[name][i];
  }

  points(name, from) {
    const start = this.at.findIndex((t) => t >= from);
    if (start < 0) return [];
    return this.at.slice(start).map((t, i) => [t, this.values[name][start + i]]);
  }
}

/** Milliseconds to wait before try number `tries`. */
export function waitBefore(tries) {
  return Math.min(LONGEST_WAIT, 500 * 2 ** tries);
}

/**
 * Keeps `feed` up to date until the returned function is called.
 * `changed` runs after every event. `ended` runs when the session is over.
 * `failed` runs after each try that did not connect.
 */
export function connect(feed, { changed, ended, failed }) {
  let socket;
  let timer;
  let tries = 0;
  let stopped = false;

  function open() {
    const opened = performance.now();
    const mine = new WebSocket(`wss://${location.host}/api/events?since=${feed.last}`);
    socket = mine;
    mine.onmessage = ({ data }) => {
      if (mine !== socket) return;
      tries = 0;
      const event = JSON.parse(data);
      if (event.topic === "session") {
        stop();
        ended();
        return;
      }
      feed.take(event, performance.now());
      changed();
    };
    mine.onclose = () => mine === socket && again();
    // A pulled cable closes nothing, so silence counts as a broken connection too.
    clearInterval(timer);
    timer = setInterval(() => {
      const quiet = performance.now() - Math.max(opened, feed.arrived);
      if (quiet > RECONNECT_AFTER) again();
    }, 1000);
  }

  function again() {
    clearInterval(timer);
    const old = socket;
    socket = undefined;
    old?.close();
    if (stopped) return;
    failed();
    timer = setTimeout(open, waitBefore(tries++));
  }

  function stop() {
    stopped = true;
    clearInterval(timer);
    clearTimeout(timer);
    const old = socket;
    socket = undefined;
    old?.close();
  }

  open();
  return stop;
}
