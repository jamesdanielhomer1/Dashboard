import assert from "node:assert/strict";
import test from "node:test";
import { doingOf, sumOf, timeOf } from "./tile.js";

const HOUR = 3_600_000;
const feed = { source: () => ({ details: { services: [{ name: "web", since: HOUR }], timers: [] } }) };
const words = (state, now = 4 * HOUR) => timeOf({ kind: "service", of: "web", state }, feed, now);

test("says how long something has been the way it is", () => {
  assert.equal(words("running"), "Up 3h 0m");
  assert.equal(words("stopped"), "Off for 3h 0m");
  assert.equal(words("finished"), "Finished 3h 0m ago");
  assert.equal(words("starting"), "Starting for 3h 0m");
});

test("says nothing when that is not known", () => {
  assert.equal(words("paused"), "");
  assert.equal(words("unknown"), "");
  assert.equal(words("running", 0), "");
  assert.equal(timeOf({ kind: "service", of: "gone", state: "running" }, feed, HOUR), "");
  assert.equal(timeOf({ state: "running" }, feed, HOUR), "");
});

const web = (state, ms, more = {}) => ({ name: "a", kind: "container", of: "a", state, pages: [{ port: 80, host: "server", ms }], ...more });

test("the line above counts what answers, and how fast that is", () => {
  globalThis.location = { hostname: "server" };
  assert.deepEqual(sumOf([web("running", 4), web("healthy", 9), web("stopped", null), web("unhealthy", 90)]), ["2 of 4 answering", "7 ms on average"]);
  assert.deepEqual(sumOf([web("failed", 5)]), ["0 of 1 answering", ""]);
  // Without a container behind it, only the page counts.
  assert.deepEqual(sumOf([web("running", 0, { kind: null })]), ["1 of 1 answering", "0 ms on average"]);
});

test("says why something is off, or how busy it is", () => {
  const busy = (cpu) => ({ source: () => ({ details: [{ name: "a", cpu, memory: 512 * 1024 ** 2 }] }) });
  assert.equal(doingOf(web("running", 1), busy(2.34)), "2.3% CPU, 512 MiB memory");
  assert.equal(doingOf(web("running", 1), busy(null)), "Running");
  assert.equal(doingOf(web("running", 1, { kind: "service" }), feed), "Running");
  assert.equal(doingOf(web("failed", 1, { why: "it ended with error 1" }), busy(1)), "It ended with error 1");
});
