import assert from "node:assert/strict";
import { test } from "node:test";

import { doing, framesOf, fromHex, inOrder, left, markOf, nearest, readFrames, time, toHex, took } from "./words.js";

test("what needs a person comes first, what is over last", () => {
  const jobs = [["done", 1], ["queued", 2], ["failed", 3], ["running", 4], ["asking", 5], ["queued", 6]].map(([status, id]) => ({ status, id }));
  assert.deepEqual(inOrder(jobs).map((job) => job.id), [5, 4, 2, 6, 3, 1]);
  assert.equal(markOf({ status: "asking" }), "blocked");
});

test("lengths of time are short", () => {
  assert.deepEqual([400, 12_000, 245_000, 7_500_000, 90_000_000].map(time), ["0s", "12s", "4m 5s", "2h 5m", "1d 1h"]);
  assert.equal(took({ started: 1000, ended: 13_000 }, 99_000), "12s");
  assert.equal(took({}, 99_000), "");
});

test("the time left is told once it can be known", () => {
  const job = { status: "running", started: 1000, percent: 25 };
  assert.equal(left(job, 11_000), 30_000);
  assert.equal(left({ ...job, percent: 1 }, 10_000), null);
  assert.equal(left({ ...job, status: "done" }, 10_000), null);
});

test("a render says what it is doing", () => {
  const progress = { first: 1, last: 48, frame: 7, sample: 16, samples: 64 };
  assert.equal(doing({ status: "running", progress }), "Frame 7, 1 to 48, sample 16 of 64");
  assert.equal(doing({ status: "running", progress: { ...progress, first: 7, last: 7, samples: 0 } }), "Frame 7");
  assert.equal(doing({ status: "queued" }), "");
});

test("the frames of a long render are filled in", () => {
  assert.deepEqual(framesOf({ frame_list: [2, 4, 9], pictures: 3 }), [2, 4, 9]);
  assert.deepEqual(framesOf({ frame_list: [1, 600], pictures: 600 }).length, 600);
  assert.deepEqual(framesOf({ frame_list: [], pictures: 0 }), []);
});

test("a frame without a picture shows the one before", () => {
  assert.equal(nearest([2, 4, 9], 6), 4);
  assert.equal(nearest([2, 4, 9], 1), 2);
  assert.equal(nearest([], 1), null);
});

test("frames can be written in several ways", () => {
  for (const text of ["1-48", "1 to 48", " 1, 48 ", "1 48"]) assert.deepEqual(readFrames(text), [1, 48]);
  assert.deepEqual(readFrames("5"), [5, 5]);
  for (const text of ["", "x", "9-2", "1-2-3", "-4"]) assert.equal(readFrames(text), null);
});

test("colours come back as they were", () => {
  for (const hex of ["#000000", "#cc4400", "#ffffff", "#1a2b3c"]) assert.equal(toHex(fromHex(hex)), hex);
  assert.equal(toHex([4, -1, 1]), "#ff00ff");
});
