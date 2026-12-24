import assert from "node:assert/strict";
import test from "node:test";
import { timeOf } from "./tile.js";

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
