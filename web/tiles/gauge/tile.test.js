import assert from "node:assert/strict";
import test from "node:test";
import { arc } from "./tile.js";

const numbers = (path) => path.match(/-?[\d.]+/g).map(Number);

test("the scale is open below and goes round to the right", () => {
  const [x1, y1, , , , large, , x2, y2] = numbers(arc(0, 1));
  assert.ok(x1 < 100 && y1 > 100 && x2 > 100);
  assert.deepEqual([x1 + x2, y1, large], [200, y2, 1]);
});

test("half of the scale ends at the top", () => {
  const [, , , , , large, , x, y] = numbers(arc(0, 0.5));
  assert.deepEqual([large, x, y], [0, 100, 20]);
});
