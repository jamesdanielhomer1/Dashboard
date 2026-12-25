import assert from "node:assert/strict";
import test from "node:test";
import { describe, limitsOf, marksOf, stepsOf } from "./tile.js";

const feed = (details, load = null) => ({ source: () => ({ details }), value: () => load });

test("memory and storage show what is free", () => {
  const memory = describe("memp", 25, feed({ total: 16 * 1024 ** 3 }));
  assert.deepEqual(memory, { big: "12.0 GiB", top: "Free", bottom: "25% of 16.0 GiB used" });
  const disk = describe("disk", 60, feed({ used: 600e9, free: 400e9 }));
  assert.deepEqual(disk, { big: "400 GB", top: "Free", bottom: "60% of 1.00 TB used" });
});

test("without details the share itself is shown", () => {
  assert.equal(describe("memp", 25, feed(null)).big, "25%");
  assert.equal(describe("cpu", 25, feed(null, 1.5)).bottom, "1.50 load");
  assert.equal(describe("temp", 40, feed({ limit: 95 })).bottom, "95°C limit");
  assert.equal(describe("temp", null, feed(null)).big, "–");
});

test("the scale follows the limits of the tile", () => {
  assert.deepEqual(marksOf({ max: 100, warning: 70, critical: 90 }), [[70, 90, "warning"], [90, 100, "critical"]]);
  assert.deepEqual(marksOf({ max: 50, warning: 40 }), [[40, 50, "warning"]]);
  assert.deepEqual(marksOf({ max: 50, warning: 60, critical: 70 }), []);
  assert.deepEqual(marksOf({ max: 50, critical: 20 }), [[20, 50, "critical"]]);
  assert.deepEqual(stepsOf(100).length, 6);
  assert.deepEqual(stepsOf(5000), [0, 2500, 5000]);
});

test("for a battery the colours are at the low end", () => {
  assert.deepEqual(marksOf(limitsOf({ metric: "upsb" })), [[0, 20, "critical"], [20, 50, "warning"]]);
});
