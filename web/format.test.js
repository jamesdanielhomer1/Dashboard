import assert from "node:assert/strict";
import test from "node:test";
import { duration, join, level, memory, metric, moment, outOf, storage } from "./format.js";

test("sizes use the right steps", () => {
  assert.deepEqual(memory(8 * 1024 ** 3), ["8.00", "GiB"]);
  assert.deepEqual(memory(1023), ["1023", "B"]);
  assert.deepEqual(storage(1_970_000_000_000), ["1.97", "TB"]);
  assert.deepEqual(storage(52_340_000_000), ["52.3", "GB"]);
  assert.deepEqual(storage(0), ["0", "B"]);
});

test("a missing value is a dash, not a zero", () => {
  assert.equal(join(metric("cpu", null)), "–");
  assert.equal(join(metric("cpu", undefined)), "–");
  assert.equal(join(metric("cpu", 0)), "0%");
  assert.equal(join(metric("temp", 47.25)), "47.3°C");
  assert.equal(join(metric("load", 1.005)), "1.00");
  assert.equal(join(metric("rx", 9_900_000)), "9.90 MB/s");
});

test("levels start exactly at their limit", () => {
  assert.equal(level("cpu", 69.9), "ok");
  assert.equal(level("cpu", 70), "warning");
  assert.equal(level("cpu", 90), "critical");
  assert.equal(level("cpu", null), "ok");
  assert.equal(level("rx", 1e12), "ok");
});

test("durations and moments", () => {
  assert.equal(duration(-5), "less than a minute");
  assert.equal(duration(5 * 60_000), "5m");
  assert.equal(duration(200 * 60_000), "3h 20m");
  assert.equal(duration((12 * 24 + 4) * 3_600_000), "12d 4h");
  const noon = new Date(2026, 11, 23, 12, 5).getTime();
  assert.equal(moment(noon, noon + 1000), "12:05");
  assert.match(moment(noon, noon + 86_400_000), /23.*12:05|12:05/);
  assert.notEqual(moment(noon, noon + 86_400_000), "12:05");
});

test("a tile can have limits of its own", () => {
  assert.equal(level("rx", 50, { warning: 40, critical: 60 }), "warning");
  assert.equal(level("cpu", 95, { warning: undefined, critical: undefined }), "ok");
  assert.equal(level("cpu", 95, { warning: undefined, critical: 95 }), "critical");
});

test("a tile can show another unit", () => {
  assert.equal(join(metric("rx", 1_000_000, "bit/s")), "8.00 Mbit/s");
  assert.equal(join(metric("temp", 100, "°F")), "212.0°F");
  assert.equal(join(metric("temp", null, "°F")), "–");
});

test("a battery is bad when it is low", () => {
  assert.deepEqual([100, 51, 50, 21, 20, 0].map((value) => level("upsb", value)), ["ok", "ok", "warning", "warning", "critical", "critical"]);
});

test("a part of something shares the unit when it can", () => {
  assert.equal(outOf(["2.69", "GiB"], ["15.7", "GiB"]), "2.69 of 15.7 GiB");
  assert.equal(outOf(["900", "MiB"], ["15.7", "GiB"]), "900 MiB of 15.7 GiB");
});
