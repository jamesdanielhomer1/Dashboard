import assert from "node:assert/strict";
import test from "node:test";

import { fitting, inWords, shade, today, weekday, yearOf } from "./year.js";

const THURSDAY = 20_811; // 24 December 2026

test("days are counted on the clock of this device", () => {
  const at = (iso, offset) => Object.assign(new Date(iso), { getTimezoneOffset: () => offset });
  assert.deepEqual(today(at("2026-12-24T23:30:00Z", 0)), { day: THURSDAY, ahead: 0 });
  assert.deepEqual(today(at("2026-12-24T23:30:00Z", -60)), { day: THURSDAY + 1, ahead: 3_600_000 });
  assert.equal(weekday(THURSDAY), 4);
  assert.match(inWords(THURSDAY, { day: "numeric" }), /24/);
});

test("a year begins on a Sunday and has gaps where nothing was measured", () => {
  const { days, average, highest, limits } = yearOf([[THURSDAY, 30], [THURSDAY - 2, 10], [1, 99]], THURSDAY);
  assert.equal(weekday(days[0][0]), 0);
  assert.equal(days.length, 52 * 7 + 5);
  assert.deepEqual(days.slice(-3), [[THURSDAY - 2, 10], [THURSDAY - 1, null], [THURSDAY, 30]]);
  assert.equal(average, 20);
  assert.deepEqual(highest, [THURSDAY, 30]);
  assert.deepEqual(limits, [10, 30, 30]);
  assert.equal(yearOf([], THURSDAY).highest, null);
});

test("four colours split the days", () => {
  const limits = [10, 20, 30];
  assert.deepEqual([null, 0, 10, 25, 30].map((value) => shade(value, limits)), [0, 1, 2, 3, 4]);
});

test("a narrow tile shows fewer weeks and keeps them readable", () => {
  assert.deepEqual(fitting(800, 150), { size: 15, gap: 3, weeks: 53 });
  assert.deepEqual(fitting(300, 150), { size: 16, gap: 3, weeks: 18 });
  assert.deepEqual(fitting(300, 60), { size: 11, gap: 2, weeks: 27 });
  assert.equal(fitting(3, 60).weeks, 1);
});
