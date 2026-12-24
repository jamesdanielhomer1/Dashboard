import assert from "node:assert/strict";
import test from "node:test";

import { curlOf } from "../../composer.js";
import { Feed } from "../../live.js";
import { isPage, progressOf } from "./views.js";
import tile from "./tile.js";

test("an agent is as far as its smallest tasks are", () => {
  assert.equal(progressOf({ progress: 12, tasks: [{ id: "a", status: "done" }] }), 12);
  assert.equal(progressOf({}), 0);
  const tasks = [
    { id: "a", status: "running", progress: 99 },
    { id: "b", parent: "a", status: "done" },
    { id: "c", parent: "a", status: "running", progress: 50 },
    { id: "d", status: "queued" },
  ];
  assert.equal(progressOf({ tasks }), 50);
});

test("only web pages become links", () => {
  assert.ok(isPage("https://example.org/a") && isPage("HTTP://box"));
  for (const bad of ["javascript:alert(1)", "data:text/html,x", "/here", "https://", undefined, null]) assert.ok(!isPage(bad), String(bad));
});

test("the command for a terminal keeps quotes together", () => {
  globalThis.location = { origin: "https://box:8443" };
  const text = curlOf("ci", `{"text": "it's"}`);
  assert.match(text, /^curl -X PATCH https:\/\/box:8443\/api\/tiles\/ci /);
  assert.ok(text.endsWith(`-d '{"text": "it'\\''s"}'`));
  assert.ok(text.includes("$TILE_TOKEN"));
  delete globalThis.location;
});

test("a live tile has the name that was sent, and only changes are taken in", () => {
  const feed = new Feed();
  const take = (data) => feed.take({ topic: "live", type: "some", seq: 1, data }, 0);
  assert.equal(tile.title({ address: "ci" }, feed), "Live tile");
  assert.equal(tile.title({ address: "ci" }), "Live tile");
  take({ ci: { data: { title: "Builds" } }, other: { data: {} } });
  take({ other: null });
  assert.equal(tile.title({ address: "ci" }, feed), "Builds");
  assert.equal(tile.title({ address: "ci", style: "agent" }, feed), "Agent task");
  assert.deepEqual(Object.keys(feed.live), ["ci"]);
});

test("an agent task needs more room, and a list scrolls instead of growing", () => {
  assert.deepEqual(tile.leastOf({ style: "agent" }), [330, 430]);
  assert.equal(tile.leastOf({ style: "table" }).length, 2);
  assert.equal(tile.leastOf({}).length, 3);
});
