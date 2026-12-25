import assert from "node:assert/strict";
import test from "node:test";

import { unseen } from "./alerts.js";
import { eventsSince } from "./happened.js";
import { Feed } from "./live.js";

test("alerts that someone acknowledged no longer count", () => {
  const feed = new Feed();
  assert.deepEqual(unseen(feed), []);
  const one = (key, acknowledged) => ({ key, acknowledged });
  feed.take({ topic: "alerts", type: "all", seq: 1, data: { alerts: [one("cpu", false), one("ups", true)], rules: [] } }, 0);
  assert.deepEqual(unseen(feed).map(({ key }) => key), ["cpu"]);
});

test("marks are asked for once, and again for an earlier time or a new alert", async () => {
  const asked = [];
  const events = [{ at: 5000, text: "a" }, { at: 90_000, text: "b" }];
  globalThis.fetch = async (path) => {
    asked.push(path);
    return { ok: true, status: 200, headers: new Headers(), json: async () => ({ ok: true, events }), text: async () => JSON.stringify({ ok: true, events }) };
  };
  const rest = () => new Promise((resolve) => setTimeout(resolve, 5));
  const feed = { alerts: null };
  assert.deepEqual(eventsSince(feed, 80_000), []);
  await rest();
  assert.deepEqual(eventsSince(feed, 81_000).map((one) => one.text), ["b"]);
  assert.equal(asked.length, 1);
  assert.match(asked[0], /happened\?from=80000$/);
  eventsSince(feed, 1000);
  await rest();
  assert.equal(eventsSince(feed, 1000).length, 2);
  assert.equal(asked.length, 2);
  feed.alerts = { alerts: [] };
  eventsSince(feed, 90_000);
  await rest();
  assert.match(asked[2], /from=1000$/);
  delete globalThis.fetch;
});
