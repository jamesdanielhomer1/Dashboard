import assert from "node:assert/strict";
import test from "node:test";
import { needsLook } from "./tile.js";

test("lists what failed, and containers that are off", () => {
  const details = {
    services: { services: [{ name: "backup", state: "failed" }, { name: "old", state: "stopped" }] },
    containers: [{ name: "films", state: "running" }, { name: "game", state: "stopped" }, { name: "job", state: "finished" }, { name: "web", state: "unhealthy" }],
  };
  const feed = { source: (name) => ({ details: details[name] }) };
  assert.deepEqual(needsLook(feed), [
    { of: "service:backup", name: "backup", state: "failed" },
    { of: "container:game", name: "game", state: "stopped" },
    { of: "container:web", name: "web", state: "unhealthy" },
  ]);
  assert.deepEqual(needsLook({ source: () => ({}) }), []);
});
