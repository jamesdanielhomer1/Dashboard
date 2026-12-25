import assert from "node:assert/strict";
import test from "node:test";

import { pieces, worthShowing } from "./states.js";

test("each state becomes a piece until the next one", () => {
  const changes = [[100, "running"], [5000, "failed"], [6000, "running"]];
  assert.deepEqual(pieces(changes, 1000, 9000), [
    { from: 100, to: 5000, state: "running" },
    { from: 5000, to: 6000, state: "failed" },
    { from: 6000, to: 9000, state: "running" },
  ]);
  // Only what is in the time that is shown
  assert.deepEqual(pieces(changes, 5000, 5500), [{ from: 5000, to: 5500, state: "failed" }]);
  assert.deepEqual(pieces([], 0, 10), []);
});

test("a time that nobody knows about stays empty, and the same state goes on", () => {
  const changes = [[0, "running"], [400, "running"], [500, ""], [700, "running"]];
  assert.deepEqual(pieces(changes, 0, 1000), [
    { from: 0, to: 500, state: "running" },
    { from: 700, to: 1000, state: "running" },
  ]);
});

test("many changes in a moment become one piece with the worst of them", () => {
  const changes = [[0, "running"], [50_000, "starting"], [50_010, "failed"], [50_020, "starting"], [50_030, "running"]];
  assert.deepEqual(pieces(changes, 0, 100_000), [
    { from: 0, to: 50_000, state: "running" },
    { from: 50_000, to: 50_030, state: "failed" },
    { from: 50_030, to: 100_000, state: "running" },
  ]);
});

test("what failed or changed comes first, and what never ran is left out", () => {
  const things = [
    { name: "calm", changes: [[0, "running"]] },
    { name: "never", changes: [[0, "stopped"]] },
    { name: "new", changes: [[50, "stopped"], [60, "running"]] },
    { name: "bad", changes: [[0, "failed"]] },
    { name: "also", changes: [[0, "running"]] },
    { name: "held", changes: [[0, "paused"]] },
  ];
  assert.deepEqual(worthShowing(things, 0, 100).map(({ name }) => name), ["bad", "held", "new", "also", "calm"]);
});
