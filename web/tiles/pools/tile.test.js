import assert from "node:assert/strict";
import test from "node:test";

import { checkWords } from "./tile.js";

const HOUR = 3_600_000;
const check = { doing: null, paused: false, rebuilt: false, percent: null, at: HOUR, found: "0 errors" };

test("the last check and the one that runs are told apart", () => {
  assert.equal(checkWords(check, 3 * HOUR), "Last scrub 2h 0m ago, 0 errors");
  assert.equal(checkWords({ ...check, rebuilt: true }, 3 * HOUR), "Last rebuild 2h 0m ago, 0 errors");
  const now = { ...check, doing: "check", percent: 25, found: null };
  assert.equal(checkWords(now, 2 * HOUR), "Scrubbing, 25%, about 3h 0m left");
  assert.equal(checkWords({ ...now, paused: true }, 2 * HOUR), "Scrub paused, 25%");
});
