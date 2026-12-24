import assert from "node:assert/strict";
import test from "node:test";
import { nearest, niceTop, runs, smallScale, timeAt } from "./plot.js";

test("scales end on a round number at or above the value", () => {
  assert.deepEqual([0, 1, 1.1, 45, 950, 1000].map(niceTop), [1, 1, 2, 60, 1000, 1000]);
});

test("gaps break a line", () => {
  const points = [[0, 1], [2, 1], [4, null], [6, 1], [20, 1]];
  assert.deepEqual(runs(points, 8), [[[0, 1], [2, 1]], [[6, 1]], [[20, 1]]]);
  assert.deepEqual(runs([], 8), []);
});

test("the cursor only finds points nearby", () => {
  const points = [[0, 1], [10, 2], [12, null]];
  assert.deepEqual(nearest(points, 9, 3), [10, 2]);
  assert.equal(nearest(points, 20, 3), undefined);
});

test("pointer positions become times inside the chart", () => {
  assert.equal(timeAt(0, 500, 1000, 2000), 1000);
  assert.equal(timeAt(500, 500, 1000, 2000), 2000);
  assert.equal(timeAt(94, 500, 1000, 2000, 94), 1000);
  assert.equal(timeAt(294, 500, 1000, 2000, 94), 1500);
});

test("a small line shows small changes, but does not blow up noise", () => {
  const close = (found, wanted) => found.forEach((n, i) => assert.ok(Math.abs(n - wanted[i]) < 1e-9, `${found}`));
  close(smallScale([10, 30]), [5, 32]);
  // 15% of the highest value, or the least that was asked for, fills the height.
  close(smallScale([100, 101]), [96.2125, 116.665]);
  close(smallScale([2, 2], 20), [-3, 24]);
  assert.ok(smallScale([0, 0])[1] > 0);
});
