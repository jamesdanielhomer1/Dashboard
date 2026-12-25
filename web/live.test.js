import assert from "node:assert/strict";
import test from "node:test";
import { Feed, waitBefore } from "./live.js";
import { METRICS, TRAIL } from "./settings.js";

const all = (value) => Object.fromEntries(Object.keys(METRICS).map((name) => [name, value]));
const one = (at, cpu) => ({ topic: "metrics", type: "reading", seq: at, data: { values: { ...all(null), cpu } } });
const many = (at, cpu) => ({ topic: "metrics", type: "readings", seq: at.at(-1), data: { at, values: { ...all(at.map(() => null)), cpu } } });

test("catching up never repeats a reading", () => {
  const feed = new Feed();
  feed.take(many([10, 20, 30], [1, 2, 3]), 0);
  feed.take(one(30, 99), 0);
  feed.take(many([20, 30, 40, 50], [9, 9, 4, null]), 0);
  assert.deepEqual(feed.points("cpu", 0), [[10, 1], [20, 2], [30, 3], [40, 4], [50, null]]);
  assert.deepEqual(feed.points("cpu", 35), [[40, 4], [50, null]]);
  assert.deepEqual(feed.points("cpu", 60), []);
  assert.equal(feed.value("cpu"), null);
  assert.equal(feed.lastKnown("cpu"), 4);
  feed.take(many([], []), 0);
  assert.equal(feed.last, 50);
});

test("silence makes readings old after five seconds, and a new one clears it", () => {
  const feed = new Feed();
  assert.equal(feed.isStale(0), true);
  feed.take(one(1000, 1), 100);
  assert.equal(feed.isStale(5100), false);
  assert.equal(feed.isStale(5101), true);
  assert.equal(feed.serverNow(700), 1600);
  feed.take(one(9000, 1), 8100);
  assert.equal(feed.isStale(8200), false);
});

test("an old reading does not count as a sign of life", () => {
  const feed = new Feed();
  feed.take(one(1000, 1), 0);
  feed.take(one(1000, 1), 9000);
  assert.equal(feed.isStale(9000), true);
});

test("nothing pretends to know the time before the first reading", () => {
  assert.equal(new Feed().serverNow(5), null);
});

test("after the server's clock is set back, readings start again", () => {
  const feed = new Feed();
  feed.take(many([5000, 7000], [1, 2]), 0);
  const list = many([1000, 3000], [3, 4]);
  feed.take({ ...list, data: { ...list.data, again: true } }, 9000);
  assert.deepEqual(feed.points("cpu", 0), [[1000, 3], [3000, 4]]);
  assert.equal(feed.values.memp.length, 2);
  assert.equal(feed.isStale(9000), false);
});

test("the page keeps one hour", () => {
  const feed = new Feed();
  feed.take(one(1, 1), 0);
  feed.take(one(3_600_001, 2), 0);
  assert.deepEqual(feed.at, [3_600_001]);
  assert.equal(feed.values.memp.length, 1);
});

test("sources are found by metric", () => {
  const feed = new Feed();
  assert.equal(feed.source("cpu").state, "starting");
  const sources = { network: { state: "error", error: "x", metrics: ["rx", "tx"], details: null } };
  feed.take({ topic: "metrics", type: "state", seq: 1, data: { sources, notices: [{ text: "n" }] } }, 0);
  assert.equal(feed.source("tx").error, "x");
  assert.equal(feed.notices.length, 1);
});

test("waits grow to ten seconds", () => {
  assert.deepEqual([0, 1, 2, 20].map(waitBefore), [500, 1000, 2000, 10_000]);
});

test("the last readings of each container are kept, and begin anew after it was off", () => {
  const feed = new Feed();
  const take = (containers) => feed.take({ topic: "metrics", type: "state", seq: 0, data: { notices: [], sources: containers ? { containers: { state: "ok", details: containers } } : {} } }, 0);
  for (let i = 0; i < TRAIL + 5; i++) take([{ name: "a", cpu: i, memory: 7 }, { name: "b", cpu: 1, memory: 1 }]);
  take(null);
  assert.equal(feed.trails.get("a").cpu.length, TRAIL);
  assert.equal(feed.trails.get("a").cpu.at(-1), TRAIL + 4);
  take([{ name: "a", cpu: null, memory: null }]);
  assert.deepEqual([...feed.trails], [["a", { cpu: [], memory: [] }]]);
});

test("virtual machines and containers keep their readings apart", () => {
  const feed = new Feed();
  const take = (sources) => feed.take({ topic: "metrics", type: "state", seq: 0, data: { notices: [], sources } }, 0);
  take({ containers: { state: "ok", details: [{ name: "a", cpu: 1, memory: 2 }] }, vms: { state: "ok", details: [{ name: "a", cpu: 3, memory: 9, used: 4 }] } });
  take({ vms: { state: "ok", details: [{ name: "a", cpu: 5, memory: 9, used: 6 }] } });
  assert.deepEqual(feed.trails.get("a"), { cpu: [1], memory: [2] });
  assert.deepEqual(feed.trails.get("vm:a"), { cpu: [3, 5], memory: [4, 6] });
  take({ containers: { state: "ok", details: [] }, vms: { state: "absent", details: null } });
  assert.deepEqual([...feed.trails.keys()], ["vm:a"]);
});

test("a reading is found by its time, unless there is none close to it", () => {
  const feed = new Feed();
  feed.take({ topic: "metrics", type: "readings", data: { at: [1000, 3000, 60_000], values: Object.fromEntries(Object.keys(feed.values).map((name) => [name, [1, 2, 3]])) } }, 0);
  assert.equal(feed.near("cpu", 2000), 2);
  assert.equal(feed.near("cpu", 3000), 2);
  assert.equal(feed.near("cpu", 20_000), null);
  assert.equal(feed.near("cpu", 70_000), null);
});
