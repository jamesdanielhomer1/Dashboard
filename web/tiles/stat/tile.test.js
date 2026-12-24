import assert from "node:assert/strict";
import test from "node:test";
import { describe } from "./tile.js";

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
